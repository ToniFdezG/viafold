# Engineering log

## 2026-12-31

### Read list boundaries directly from each saved section

The [reader test](crates/kernel/src/saved/io.rs) reproduced an indexing
panic on an impossible expected list count and an empty offsets table.
The shared decoder now validates the stored count first and borrows
eight-byte words. Verify empty rows, little-endian order, every truncated
prefix, unaligned data and out-of-range counts. No format change.

[Compare allocations, startup and warm calls](docs/measurements.md#read-list-offsets-in-place).
Seven graph files round-tripped byte for byte. The three larger graphs
avoided 45 allocations apiece. The [first x86-64 memory sample and
separate HTTP check](docs/performance.md#compare-the-cli-and-the-server-separately)
distinguish mapped executable pages from anonymous ones. The CLI
load checks do not measure import-cache refresh.

### Wait for the shutdown sample without losing its signal

The [Linux peak-memory test](scripts/test_performance_memory.py)
timed out in [the mixed CI suite](https://github.com/ToniFdezG/viafold/actions/runs/53021732077/job/164176345411).
An inherited blocked interrupt reproduced the timeout locally, though
the CI process mask is unknown. Block the interrupt in the test child
before announcing readiness and consume it synchronously. The child
still commits 24 MiB at shutdown while the launcher retains 64 MiB.
All seven Linux tests passed, including 300 separate ordinary runs of
the shutdown case and 100 with an inherited mask. No change to the
engine, the monitor or its timeout.

### Trace a directed approach on the public r5r sample

[Check the source, a round trip and controlled map copies](docs/reference-checks.md#trace-the-one-way-approach)
with the published 0.1.0 and R5 7.6. Removing one direction annotation
on a temporary copy changed 504 transit results in the single departure
and 3,375 across the window. All other transit cells and all walk-only
cells stayed unchanged. R5 returned the same times on all four copies.
The physical entrance is unverified. Keep the map direction.

[Reverse a synthetic spur](tests/streets/landings.rs) and check stop
access, both journey clocks, matrix rows and strict accessibility
before and after loading. The final walk takes 179 whole seconds
in the analytical search and 180 in the itinerary. Preserve this
difference in the [station example](docs/stations.md#keep-a-connected-entrance-or-exit).
No graph or search change.

### Check contributor guidance and identify the published software

[The support example](SUPPORT.md#example-report) reproduced the
300 and 301 second transfer boundary offline with the public wheel.
[Check the issue forms](scripts/check_community.py) for required fields,
unique labels and links to private reporting. Review the conduct guide
and pull request template without posting a report.

[CITATION.cff](CITATION.cff) passed schema validation and BibTeX
conversion. The version, date and commit match the 0.1.0 release.
Two runs of the [r5r comparison](docs/reference-checks.md#reproduce-the-r5r-examples)
on macOS ARM64 reproduced all ten rows with the released command,
including the differences on the first network. These are answer
checks. Independent human first use remains open.

### Review dependency advisories and rehearse a maintenance change

The [read-only inventory](scripts/check_advisories.py) checked 93
registry package versions in the lock, one Python build backend and
seven action releases against GitHub's reviewed and malware records.
There were no matches at this check. Two historical controls matched
the affected releases and cleared on the corresponding fixes. See
[limits and private triage](SECURITY.md#check-public-advisories).

We [simulated a transitive finding](scripts/test_advisories.py),
restored the reviewed dependency and [prepared a local patch](docs/releasing.md#repeat-the-maintenance-drill)
in a disposable copy of 0.1.0. The workspace version alone changed the
notice digest. After reviewing the inventory and checksum, all 772
tests of that release, the demo, guarded wheel, ZIP, installation and
rollback passed on macOS ARM64. The current workspace, demo, Python,
workflow syntax and diagram checks also passed. No public incident,
version or registry change was involved.

### Rehearse a partial Python release and a version withdrawal

Use the [pinned 0.1.0 files](docs/releasing.md#rehearse-a-partial-upload)
and the public version inventory. Restore only missing original wheels
in eight local scenarios. Reject a changed file, a duplicate, a link
or an incomplete starting inventory. Test version, repository, tag,
digest and upload guards for both release workflows. Six offline
resolutions demonstrate that an exact pin can still select a withdrawn
version. Check the fallback lock, binary identity, example matrix and
[shared contracts](scripts/check_contract.py) on macOS ARM64. Repeat the
workspace checks, demo and [recovery tests](scripts/test_recovery.py).
The simulation neither submits files nor changes registry state.
A live recovery needs a separately reviewed handoff.

### Separate resident executable pages from the CLI memory peak

The [four-build check](docs/performance.md#a-second-look-at-scheduled-arrivals)
repeated 32 blocks on Linux ARM64. Scheduled arrivals at `705adbe`
matched the 0.1.0 responses and used 256 KiB more at the median peak.
In 12 separate samples per build, the median executable mapping grew
by 320 KiB and private dirty pages grew by 6 KiB. These categories
overlap. The samples do not locate the peak or explain a different
host's results.

Run the [new probe](scripts/performance/residency.py) only on request
after the timed suite. Compare replies before reading the measured
child's maps. Check identity, units, incomplete samples and redaction
[with synthetic maps and a live Linux process](scripts/test_performance_residency.py).
Verify all 18 combinations locally with separate launches, the
workspace checks, Python tests and demo. Retain the previous JSON format.

### Preserve the upload benchmark's encoder contract

The first installed-client run failed when the concurrent upload
test supplied its existing pre-encoded request. Reproduce this in the
[standalone measurement](scripts/measure_uploads.py). Keep the encoder's
operation and bytes unchanged. Each reader now takes its own snapshot
of the matrix dimensions before sending data. All 76 installed-client
tests passed on Python 3.11, 3.13 and 3.15 on macOS ARM64. Each admission
mode returned all 64 identical inventory responses with 32 clients and
1 MiB requests. Recheck the schema and independent table reader.

### Check routing schemas and reject incomplete matrices

Validate [22 examples](scripts/check_contract.py) against a standalone
[schema](schemas/routing.schema.json) and compare successful results
across the verified 0.1.0 and development commands. Exercise strict
and estimated arrivals, a one-second deadline, invalid input and
recovery. Check all three direct modes in both directions. Test the
[reader](scripts/check_readers.py) and [installed client](scripts/check_install.py)
with missing, extra and reordered rows.

The previous client accepted one row and `end.rows = 1` for a
two-row matrix. An empty HTTP reply with `end.rows = 0` also passed
for all three matrix operations. Both transports now check the
requested dimensions and order. The client keeps just the clocks,
ranks, direction and axis sizes for validation. A consumer must
still discard partial results. The schema covers individual routing
records. Calendar validity and graph-dependent rules remain engine
checks. The workspace passed 784 Rust tests, the demo, static checks,
195 script tests and 26 diagrams on macOS. Four Linux checks run in CI.
The platform jobs compare the two commands using verified archives.

### Rehearse an upgrade with the published client and command

Use the [reviewed 0.1.0 files](scripts/check_previous.py) for rollback
in the [platform check](.github/workflows/platforms.yml). Check the
archive and wheel against the release manifest before using either.
Reject an incomplete download, a different command, an unrecognized
artifact or an existing destination.

Exercise the old and new clients with [both commands](scripts/check_compatibility.py)
and both graphs. Check stream and loopback responses, restored bytes
and rejection of bad input. [The example](docs/upgrading.md#rehearse-a-switch)
passed locally on macOS ARM64 with the published version and the
wheel built at `02b0ab1`. Its three queries cover a small part of
the interface. Document the patch, minor and deprecation policy
separately from graph formats. Check the workspace, Python tools,
offline install, standalone switch and demo.

### Identify recoverable failures without exposing a graph path

Reproduce the path disclosure on a missing graph. Preserve the
[reader's diagnosis](crates/kernel/src/error.rs) across byte, file
and pinned reads. Distinguish ZIP input by its signature and require
a complete graph header before reporting an unsupported version.
Use fixed [command messages](src/bin/viafold/diagnostic.rs), HTTP
headers and [client advice](docs/installation.md#recover-from-a-failed-request).
Keep query failures distinct from incomplete replies and valid
unreachable results. A lost connection may follow partial work.

Exercise graph replacement, malformed input, a broken pipe and
invalid HTTP advice. Check the [installed readers](scripts/check_readers.py)
on macOS ARM64 with CPython 3.11, 3.13 and 3.15. Using Python 3.13,
pair each Python client with both the 0.1.0 and development commands
over streams and HTTP. Use a graph built by each command. Both clients
opened both graphs and recovered after a rejected field. The first
transfer and the two unreachable destinations matched. Graph bytes
stayed unchanged. Earlier binaries may
report only a general failure. The detailed Rust error can contain
a path and should stay local.

### Investigate the scheduled arrival memory signal

Verify the [fourth report](https://tonifdezg.github.io/viafold/?run=52990521648-1&service=scheduled&operation=arrive&baseline=previous&metric=stream_peak_rss_mib)
for `a26b677` and the three previous files against the permanent
archive. Check the panel in Chromium and WebKit. All 18 comparison
groups matched. Scheduled arrivals in the CLI used 2.90% more peak
RSS than `dda76ed` on the shared Linux host.

Repeat the same synthetic stream on macOS 26.6 arm64 using the two
release builds, 32 alternating pairs and 32 self comparisons.
All replies matched. The paired median increase was 0.46% (25 of
32 pairs) and the self comparison was flat. With one shared graph
file and 32 additional pairs, the median peak difference was zero
on `info`, +56 KiB on arrivals, +80 KiB on departures and −96 KiB
on matrices. These process measurements include resident code.
In a separate native probe of the same 120 queries the largest
sum of live allocation requests differed by four bytes on arrivals,
with identical retained bytes at the end of each run. Requested sizes
exclude allocator overhead, stacks and mapped pages. Repeat on Linux
before attributing the difference to the engine.

### Preserve the earliest downstream arrival on crossing schedules

Reproduce the 35-minute result in the [two-vehicle test](tests/reference/schedules.rs).
Group scheduled trips by their clocks in unpriced matrices. When a
dwell changes only departure order, check whether two interleaved
sequences can still share one scan. Compare the 25-minute arrival
with all boardable trips. Check predictions, cancellation, competing
readers, graph reload and [two dense controls](scripts/check_schedules.py).

On [three networks](docs/measurements/matrix-schedules.md), 159 times
shortened at each walking budget in a selected panel of 1,827 cells.
All changed minutes matched detailed journeys. Differences remain
from walking and frequency draws. Fares and transfer rules are
unchanged. In ordinary requests all 25,344 cells per native mode
and 24,576 CLI cells matched. Warm native p95 fell in 68 of 72
pairs. Report CPU, wall time and peak memory with the
[separate control](docs/measurements/matrix-schedules.md#separate-the-cost-of-the-new-scan)
for the selection and scan. Check the workspace, generated
timetables, demo, Python tools and diagrams.

### Repeat the first CLI CPU signal

Check the [third published report](https://tonifdezg.github.io/viafold/?run=52976743602-1&service=scheduled&operation=matrix&baseline=release&metric=stream_cpu_total_s)
for `dda76ed` byte for byte against the archive. Recheck both
earlier records and exercise the panel in Chromium and WebKit.
All 18 response comparisons matched. On the hosted Linux runner,
the median paired process CPU change for the scheduled matrix was
+3.24% against 0.1.0. On macOS 26.6 arm64, repeat the same CLI
workload with 32 alternating pairs and 32 self comparisons. The
median paired changes were −0.28% (14 increases) and −0.48%
respectively. This does not resolve host-specific variation on Linux.

### Use the same process measurements in standalone tools

Reproduce the inflated Linux high-water mark with the same small
graph and the previous stream, HTTP, route and journey drivers. With
64 MiB more in the Python caller they reported 85 to 92 MiB. With
[one shared monitor](scripts/measure_process.py) the same Linux ARM64
commands reported 8.15 to 9.04 MiB across both caller sizes. This
corrects accounting. It changes no engine allocation.

Use a separate process group per trial and collect costs through exit.
Check the startup deadline on an incomplete listening line, an early
exit, a stalled frame and an allocation during shutdown. Exercise the
build, CLI, HTTP and native comparisons plus exports and the installed
upload client on macOS ARM64. Keep the prior Linux figures for historical
context only. CPU and elapsed times there include monitor overhead.

### Separate CLI latency and measure the native memory peak

Link the [live dashboard](https://tonifdezg.github.io/viafold/) after
checking its [first deployment](https://github.com/ToniFdezG/viafold/actions/runs/52969913929).
Compare the downloaded JSON byte for byte with the Git archive and
inspect all 18 comparisons. The first run of `e868c73` matched the
responses for both timetables, three queries and three baselines.

Reproduce an inflated Linux RSS measurement by changing only the
launcher's allocation. With the same Linux ARM64 binary and graph,
adding 64 MiB took the old reading from 16 to 80 MiB. Keep archived
downloads intact and hide protocol 1 Linux memory readings in the UI.
[Test allocation during shutdown](scripts/test_performance_memory.py)
as well as during import. On the two synthetic timetables, adding
64 MiB to the launcher left all 12 server peaks below 10 MiB.

Start a [new series](docs/performance.md) with separate CLI and HTTP
p50, p95, CPU and peak RSS. Check full replies on both interfaces and
reject changed cells, missing frames, stalls and unsuccessful exits.
Exercise both protocols in Chromium and WebKit at four viewport widths.
The workloads are synthetic. Repeat signals on a controlled host.

### Check the first public notebook and platform installs

[All three hosts](https://github.com/ToniFdezG/viafold/actions/runs/52971410054)
passed with the released ZIP, shell and CPython 3.11 and 3.15. Compare
the [public notebook](examples/first-trip.ipynb) with `057a925`, then run
all five code cells in a fresh JupyterLab session. Verify the map,
missed transfer and exact arrival. The automated test leaves the
first-time reader check open.

### Pass the first-use arguments through system Bash

Reproduce the [macOS runner failure](https://github.com/ToniFdezG/viafold/actions/runs/52969563787/job/164001916208)
under Bash 3.2. With unset-variable checks enabled, expanding an empty
array stopped the script before either installation. Use positional
arguments and [exercise all three host selections](scripts/test_first_use.py)
with spaces in both interpreter paths. Keep the notebook on Linux.

### Try the public files from a shell and Jupyter

Test the public 0.1.0 ZIP and wheels on macOS 26.6 ARM64. Verify the
[reviewed manifest](RELEASES.md#010), all eight release assets and
the wheel hashes in the uv lock before installation. Use `unzip`
and `/bin/sh` to run the five-record example with an empty executable
search path. Match the executable with PyPI on CPython 3.11.18 and
3.15.3 and check both rows and the exact arrival. A binary-only pip
dry run on 3.13 selected the same wheel. All installs used uv.

Run the [new notebook](examples/first-trip.ipynb) in a fresh Python
3.13 kernel. Check both file digests, the plotted coordinates and
values, the 300- and 301-second transfer margins and the last walk.
Also run in a new project with JupyterLab 4.7.0. Check failure on
stale output, a different interpreter and a missing map. Test both
shell snippets against the [packaged instructions](python/viafold/_example_data/README.txt).
Track the [three native hosts](.github/workflows/first-use.yml) and
the first independent readers separately.

### Compare revisions and preserve aggregate results

Run [paired performance checks](docs/performance.md) with the same
synthetic inputs on scheduled and frequency service. Compare `029ec06`,
its first parent and `v0.1.0` locally on macOS ARM64. All 18 comparisons
matched. Each service included 2,112 matrix cells and 48 route requests
split equally between departures and deadlines. A small memory signal
on an earlier trial did not recur. Keep cost signals advisory.

Exercise [missing trips and incomplete replies](scripts/test_performance.py),
[archive validation](scripts/test_performance_archive.py), append-only
writes on a [temporary Git remote](scripts/test_performance_workflow.py),
and dashboard navigation in Chromium and WebKit. Keep raw replies and
graphs outside the archive. Check the first hosted run and Pages after
integration.

### Publish the first Linux image

Release [`ghcr.io/tonifdezg/viafold:0.1.0-r1`](https://github.com/ToniFdezG/viafold/pkgs/container/viafold) from [`825278d`](https://github.com/ToniFdezG/viafold/commit/825278dd4d6463476466ecdc983001991a3dd92b).
[Build both native images](https://github.com/ToniFdezG/viafold/actions/runs/52956765669), [rehearse the upload](https://github.com/ToniFdezG/viafold/actions/runs/52957319464)
and [publish the same index](https://github.com/ToniFdezG/viafold/actions/runs/52959007069). [Check both public downloads](https://github.com/ToniFdezG/viafold/actions/runs/52959588619)
without registry credentials. Verify the one-command demo, graph reuse
and the extracted Compose example. Test rollback with the previous
local images on ARM64 and emulated AMD64. No earlier public image exists.
Update the [skill](skills/viafold/references/command.md#run-with-docker)
and check the versioned demo command across the guides.

### Prepare a reviewed Linux image for GHCR

Reload both native images from OCI before the CLI and Compose checks.
[Assemble an index](scripts/container_index.py) for an approved main
revision and [verify it before publication](docs/releasing.md#publish-the-linux-image).
Check mismatched platforms, revisions, layers, links and runtime defaults.
In an isolated registry, compare the version, latest and digest with
the candidate and retrieve all layers unchanged. Keep package writes
out of routine CI. Public access still needs a separate download check.

### Include the Compose example in the Linux image

[Extract the example](docs/docker.md#copy-the-examples-from-the-image)
from the image. Compare the included files with their sources and
regenerate the two synthetic feeds. Run [the Compose checks](scripts/check_compose.py)
using the extracted configuration. Check the in-memory demo and add
[an optional rollback test](scripts/check_container.py) for read-only
graphs. ARM64 and emulated AMD64 return all five records through an
upgrade and rollback. Check the private gateway on ARM64. Generate
TLS certificates outside the image.

### Run the first trip without a checkout

Add [`viafold demo`](docs/installation.md#try-the-cli-without-any-files)
using the existing in-memory builder and stream dispatcher. Give every
enabled command its own help and a versioned manual link. Check both
help flags, the default and minimal builds, the [extracted command](scripts/check_cli.py)
and all five records against a saved graph. No input, file or server
is needed. The 0.1.0 downloads predate these additions.

## 2026-12-30

### Link the CLI badge to its published version

The GitHub image proxy returned `release: invalid` while the source
badge and the latest GitHub Release both reported `v0.1.0`. Pin the
[README](README.md) badge to that download and [test its version and
link](scripts/test_release_metadata.py) against the release metadata.
Group the badges by distribution, interfaces, data, analysis and guides.
Check the images, links and layout at six widths from 320 to 856 pixels.
Keep the [Docker build](docs/docker.md) distinct from registry downloads.
The published CLI and wheels are unchanged.

### Serve saved graphs on a private Compose network

Keep the [builder](docker/compose.yaml) offline and the graph volume
read-only in the server. Add a [gateway](docker/nginx.conf) with
mutual TLS and no published port. [Check both examples](docs/docker.md#check-the-deployment)
against the command from `b6d00b5`. Verify five matching records
across restart, two service clocks, graph replacement and eviction,
denied requests, saturation, recovery and orderly shutdown. Run the
workspace, Python and diagram checks. Extend the native Linux CI
jobs to exercise Compose. All admitted clients can query every graph.
Certificates are temporary and no image was uploaded.

### Isolate a wait on reused HTTP connections in Docker

Reproduce the wait after the headers with the bundled matrix on
Linux ARM64. Add a [socket test](src/bin/viafold/http/transport/tests.rs)
and a `--tcp-nodelay on|off` server option. Record it in the HTTP
driver and reject mismatched comparison settings. Check the
[three networks](docs/measurements/container-http.md), CLI and
installed wheel, loopback limits, graph replacement, workspace and
Python tests. Short replies benefit in some workloads. Keep the
default because CPU and tail latency can rise. Routing, matrix
sampling, graph files and the published 0.1.0 packages are unchanged.

### Build and check the Linux command image

[Build the CLI](Dockerfile) on ARM64 and emulated AMD64 with a
restricted context and pinned base images. Keep the verified standalone
bundle and the runtime in the final image. Add Linux ARM64 to the
[registry inventory](scripts/check_notices.py). The same 80 packages
cover all four targets. Check the actual bundle and reject a changed
example, license, inventory or extra file. On Docker Desktop, reopen
one synthetic graph twice per architecture with one CPU, 256 MiB,
no network and read-only mounts. All five records match the macOS
arm64 command from PyPI byte for byte. Run the workspace, Python,
demo and documentation checks. Add [native container CI](.github/workflows/containers.yml).
No image upload or cross-platform speed comparison.

### Publish and verify Viafold 0.1.0

Ship the [standalone CLI](https://github.com/ToniFdezG/viafold/releases/tag/v0.1.0)
and [Python wheels](https://pypi.org/project/viafold/0.1.0/) from [one build](https://github.com/ToniFdezG/viafold/actions/runs/52825307756)
of `c2ab2f8`. Match all eight release assets and all three wheels to
the reviewed bytes. Verify all three PyPI attestations. Check public
installs on [Linux, macOS and Windows](https://github.com/ToniFdezG/viafold/actions/runs/52828624271).
Link both packages from the README and record [first-use results](docs/agents.md#after-publication-of-010).
The session with the skill found Viafold. The one without it missed
the project. The installed example passed in a separate session.
Correct the time argument that the trial initially got wrong. Compare
the four [Python methods](docs/first-journey.md#choose-a-python-method)
in the skill with the installed package. A fresh session with the
revised guide used all four methods correctly. Both medians matched
the ordered results of 30 separate departure minutes per window.
A human first reading and the live PyPI layout remain unverified.
Run the workspace, demo, Python and documentation checks. Leave
the routing behavior and published artifacts unchanged.

### Plan two matrix fixes after 0.1.0

Prioritize [scheduled overtaking and exact frequencies](ROADMAP.md#resume-routing-comparisons)
after release. In isolated trials against `b6d38bf`, the overtaking
prototype left all 1,152 ordinary results unchanged across three graphs.
Of 609 departures chosen to expose overtaking, 285 changed. All 285
then agreed with `journey_matrix` in whole minutes. Seven other differences
remain. The grouped frequency prototype matched 810 values from expanded
timetables and 270 mixed-service controls. All three original graphs
lacked exact periods, so those checks used synthetic schedules.

Keep transfer handling separate. On one graph the revised transfer
prototype took 8.0% longer across eight paired warm runs. Recheck
the [five-minute connection](docs/accuracy.md#a-transfer-takes-exactly-five-minutes)
using all four Python calls. A fresh agent with the skill folder alone
could identify the calls but lacked the window parameters and the
fixed-departure transfer guarantee. Expand the [skill acceptance test](ROADMAP.md#make-the-first-trip-easy-to-reproduce).
Check links and diagrams, run the workspace checks and replay the
bundled example. The prototypes remain outside the release.

### Preserve the Python typing marker across checkouts

Reject [the first retained build](https://github.com/ToniFdezG/viafold/actions/runs/52815034605)
before tagging. Its Windows wheel passed on Windows and failed on
macOS. Git converted the single line feed in `py.typed` to CRLF.
Reproduce the difference in a [checkout test](scripts/test_package.py)
covering 50 inputs. Pin the marker to LF and keep byte comparisons
unchanged. Run the workspace, Python, packaging and documentation
checks and the demo. The [release procedure](docs/releasing.md)
requires a new set of files from the reviewed revision.

### Plan first use and maintenance after 0.1.0

Group the [roadmap](ROADMAP.md) by release stage. Add checks for
[first use](ROADMAP.md#make-the-first-trip-easy-to-reproduce), passenger
transfer rules, [upgrades and recovery](ROADMAP.md#make-installation-and-upgrades-reliable),
dependency alerts, [contributions and citations](ROADMAP.md#support-contributors-and-researchers).
Keep Docker first after publication. Check local links and diagrams,
run the workspace checks and replay the bundled example. The new
items are planned work. Package contents and routing behavior are unchanged.

### Show when a physical connection violates a GTFS transfer rule

Verify the [five-minute transfer](docs/accuracy.md#a-transfer-takes-exactly-five-minutes)
with the packaged `9869020` command on macOS arm64. Test 299, 300
and 301 seconds and a prohibited change. Compare the sampled matrix
and accessibility count with the detailed route and journey matrix.
Add the result to the Python page, skill and API guidance. Repeat the
package, example and documentation checks. The two searches still
apply different transfer rules.

### Explain two limits of sampled travel times

Repeat the [scheduled and frequency examples](docs/accuracy.md#choose-between-sampled-and-scheduled-times)
on macOS arm64 with the `f1c900b` CLI. The matrix misses an overtaking
trip and the 28-minute score changes. Test the boarding boundary
and reorder the input. Compare five seeds on an exact period with
separate scheduled departures. Check `route` and `journey_matrix`
independently. Update the Python page, release notes, protocol and
skill. Run the workspace, demo, package and documentation checks.
The [matrix regressions](ROADMAP.md#resume-routing-comparisons)
remain open. This change leaves routing behavior unchanged.

### Prepare the versioned installation guides for 0.1.0

Separate the [registry instructions](docs/installation.md#from-pypi)
from local preview and CLI setup. Check that the README, installation
guide, [agent guide](docs/agents.md) and skill use the distribution
version and that the [release notes](RELEASES.md#010) cover the
same version. Recheck links, diagrams, the skill, workspace and demo.
Run the public CLI example on the review host before the Python upload.
The [three-host installation check](docs/releasing.md#test-the-public-downloads)
needs both public channels.

### Isolate the Windows Markdown build from consumer installation

The [Windows check](https://github.com/ToniFdezG/viafold/actions/runs/52803169968/job/163445622901)
failed before building the candidate. The renderer depends on a
native extension without a CPython 3.13 wheel for Windows. Allow only
`comrak` 0.0.16 to build from source in the [review environment](scripts/with_release_tools).
Test the arguments for all three hosts and run a clean source build
of the extension on macOS. Check the rendered page, Twine, workspace
and demo. Native Windows verification remains a separate CI check.

### Check downloads on a clean host after publication

Use the [reviewed provenance digest](docs/releasing.md#test-the-public-downloads)
to verify GitHub downloads and the three PyPI wheel hashes. Compare
the installed native command with the standalone ZIP and run the
examples with no compiler on the consumer path. Exercise altered
archives, dependencies, sources and lockfiles in the script tests.
Rehearse with the macOS arm64 pair from `d875275` and a temporary
file index. Run actionlint, the workspace checks and the demo.
Public installation on all three platforms still needs a live release.

### Schedule a public performance history after 0.1.0

Add [automated measurements and a dashboard](ROADMAP.md#track-performance-over-time)
after Docker. Reuse the paired checks and track changes in journey
coverage alongside resource use. Check the roadmap links and the
existing measurement procedure. This is a plan only. The release
workflows and publication settings are unchanged.

### Separate matrix performance, accessibility and journey coverage

Replace the headline on the [README](README.md#how-viafold-compares)
and [Python page](python/PYPI.md#check-the-evidence). Compare the
`9e12058` command with [both r5r examples](docs/reference-checks.md#reproduce-the-r5r-examples)
and archived OTP responses on three graphs. The public matrix check
reproduced a difference on one rail approach. The cause remains open.
Check the 45-minute counts, both walking controls and 109 deadlines.
Reanalyse the historical timings separately from the preview replay.
Run the documentation, demo, wheel and Markdown rendering checks.

### Verify both release channels against one platform run

Keep ordinary CI disposable. Require the exact main commit to
[retain tested files](docs/releasing.md#retain-one-approved-build).
Compare each host record, wheel and ZIP before creating a common
provenance record. Require the public command assets to match before
passing the wheels to the [protected publishing job](.github/workflows/publish.yml).
Exercise altered checksums, mixed runs, changed files during copying
and incomplete input sets in the [collector tests](scripts/test_collect_release.py).
Check both workflows with actionlint and simulated API responses.
Run the workspace checks, script tests and demo. Live retention,
registry publication and public installation need separate checks.

### Test a separate Python distribution without changing the preview

Require the clean commit for [distribution metadata](docs/installation.md#test-distribution-metadata).
Keep the preview classifier in the source. Pin project links to the
build revision and test the public install requirement against a local
directory. Both macOS arm64 builds passed the page, example, rollback
and strict Twine checks. The page and consumer checks each rejected
the other build mode. Run static checks, the script tests, workspace
suite and demo. Registry installation needs a published version.

### Compare the standalone archive with its exact wheel

Recheck names, modes and contents when [recording a candidate](scripts/prepare_candidate.py).
The command is selected from its wheel tag during inspection.
Keep packaged text identical across checkout platforms.
A new [regression test](scripts/test_cli.py) changes the executable
and regenerates the ZIP checksum. The independent ZIP check accepts
the sidecar. Pair verification rejects the mismatch. Check all three
layouts with synthetic archives, run the script suite and repeat the
offline switch and rollback with the macOS arm64 pair at `9e12058`.
Foreign binary inspection still requires native installation tests.

### Record the integrated 0.1.0 preview checks

The [platform jobs](https://github.com/ToniFdezG/viafold/actions/runs/52791652513)
at `9e12058` built the wheel and standalone ZIP on Linux x86_64,
macOS arm64 and Windows x86_64. All three verified the example,
replacement and rollback. Link each tested build in the
[installation guide](docs/installation.md#platform-scope). The
local macOS arm64 packages from the same commit passed the offline
walkthrough, dependency and notice checks, the 65 installed tests
on five CPython builds and the [concurrent reader checks](docs/measurements/graph-admission.md#verify-the-integrated-preview).
The additional [full pool test](docs/measurements/python-readers.md#close-a-full-pool)
was introduced separately at `3e22926`. A clean build reproduced
the results and notices. Its binary differed in the build UUID
and local signature. Recheck the documentation and demo.
Public installation still requires an approved release.

### Exercise the packaged command and Python readers under load

Run the [fixed schedule](docs/measurements/http-rate.md#check-the-packaged-command)
and [varied requests](docs/measurements/http-recovery.md#vary-the-requests-to-the-packaged-command)
on three graphs. Across all trials including interrupted pairs, the
ZIP at `3876443` returned 526,110 verified responses out of 798,720
scheduled calls. Of the verified replies, 8,068 were late. Count
268,822 refusals, 3,731 calls without a client and 57 expired before
sending. The mixed schedule, saturation tests and clock interruptions
make the aggregate unsuitable for estimating throughput.

[Repeat two hours of bursts](docs/measurements/graph-admission.md#check-recovery-for-two-hours).
Check 22,080 matching replies and 720 probes. All 120 idle samples
returned to one thread and the listener. The wheel at
`fc9205c` on macOS arm64 contains the same executable.
[Use 24 readers](docs/measurements/graph-admission.md#share-the-installed-wheel-between-readers)
on CPython 3.13 and free-threaded 3.14. All 12,288 completed queries
matched, with 984 additional partial reads. Verify the pool is
empty after close. Connect [eight independent Python processes](docs/measurements/graph-admission.md#connect-independent-python-processes)
to a single service in two rounds. Match another 6,144 replies
across the three graphs and close 492 partial streams.
With the [packaged example](docs/measurements/graph-admission.md#repeat-on-the-packaged-example),
recover 6,144 waiting places and match 2,048 matrix streams during
128 controlled shutdowns.

Run the workspace checks and demo. Keep the current resource
limits. The timing differences changed with the run order.
Measure the expected workload and caller deadlines on the deployment
host before choosing a queue size.

### Close a full Python pool with concurrent readers

The [installed reader check](scripts/check_readers.py) starts 16
callers for four places in each [upload mode](docs/python.md#wait-before-uploading-a-large-request).
Keep every first row until the client has refused the 12 excess calls.
Close the pool, verify the remaining rows and final counts, then
check that the pool has no connections or active requests.

Repeat 32 times per interpreter on macOS arm64 with the wheel at
`fc9205c`. Exercise CPython 3.11 through 3.14 and free-threaded 3.14.
In a separate control, both modes detected an extra place, a missing
place and a missing close. Run the installed tests, Python checks,
workspace checks and demo. The test covers client admission and
cleanup on loopback. Measure server throughput separately.

### Qualify the 0.1.0 preview on three build hosts

The [integrated jobs](https://github.com/ToniFdezG/viafold/actions/runs/52778910042) at
`b55752d` built and tested the Python and CLI pair on Linux x86_64,
macOS arm64 and Windows x86_64. Check the [host and tag table](docs/installation.md#platform-scope)
and [publication steps](docs/installation.md#before-publishing).
Each build verified offline installation, the example and rollback.
The jobs retain checksums and discard the packages.

Rebuild with the comparison text at `1044307`. Check the 42 distinct
public URLs across the page and package metadata, including 16
heading targets in the pinned source. Run the workspace checks and
demo. Keep the preview upload guards.
Confirm ownership and approval before rebuilding final artifacts.
Registry and release download tests require a public release.

### Show matrix and journey benchmarks alongside coverage

The [README](README.md#how-viafold-compares) and [Python package page](python/PYPI.md#check-the-evidence)
now summarize two historical networks. Checked 291,200 distinct
matrix results against r5r, including 47,973 missing trips. Recomputed
[startup, first call and warm ranges](docs/reference-checks.md#startup-and-first-matrix)
from four archived runs per engine and network at `bb26fa3`.
Compare Viafold `plan` with OTP 2.10.0 on A (`bb26fa3`) and B
(`304ef32`, full headway wait). The two search windows differ.
Private inputs and synthetic demand limit generalization.

Verified the workspace, demo, diagrams and documentation links.
Rendered the local macOS ARM64 wheel, checked it with Twine and
ran the offline examples. Checked both pages at four widths with
light and dark themes and images on and off. A public rerun on
redistributable inputs and independent replication remain open.

### Exercise project initialization in the offline consumer check

Use `uv init --bare --offline` to create the [test project](docs/installation.md#verify-an-offline-installation).
Install the wheel by its local path. Keep the same project during
replacement and rollback. Test the order of the commands and the
restrictions on downloads, indexes and source builds. Run the
workspace checks, demo, Python checks and installed tests.

A third local Codex session with the rendered page at `ffad3ff`
kept its project, used the renamed feed and reproduced the matrix
and closure without an initialization error. Its graph matched the
independent build byte for byte. Repeat the [discovery comparison](docs/agents.md#measure-discovery-separately)
after integrating the skill. Both pairs identified Viafold only
with the skill. Neither comparison measured a public installation.

### Check for an existing Python project before initialization

In a second fresh session at `a831337`, the cache option and route
filter worked immediately. The client still tried to initialize an
existing project before completing the example. Put the file check
inside the [shell example](python/PYPI.md) and give Windows users
separate instructions. [Reject](scripts/test_project_page.py) a
missing check or offline option.

On macOS arm64, run the block twice with a local wheel and an empty
cache. Verify the second run preserves the project file. Check both
matrices and the closure again from the saved graph. Run workspace
and package checks, the demo and the local rendering. Windows
shell instructions still need a separate first-use check.

### Test the rendered page in an existing project

A fresh Codex session with the rendered [Python description](python/PYPI.md),
a local wheel at `e0a4bd6` and two synthetic files ran both departures,
checked the final second and reopened the saved graph. Closing R2
reduced the reachable jobs from eight to three on both graphs.
The session tried to initialize an existing project, could not write
its default cache and had to infer the new feed name.

Skip initialization for existing projects, explain the cache option
and use [the ZIP stem](docs/installation.md#your-first-network) in
the route filter. Reproduce the unknown feed error with the old ID.
Reject a missing offline option in the [install block](scripts/test_project_page.py).
Run the workspace checks, demo, Python checks, wheel and CLI tests.
This exercise covers local installation. A human review and a public
installation remain open.

### Take the Python example from an empty directory to a saved graph

Pin the examples, diagrams and [assistant guide](docs/agents.md)
in the [Python project description](python/PYPI.md) to `94975c9`.
Check 40 public URLs, 21 pinned objects and 14 heading targets.
In the local PyPA rendering a command option wrapped after the two
hyphens. Put the three uv commands on separate lines. Check light
and dark colors, with and without images, down to a width of 320 pixels.

On macOS arm64, start with an empty project and only uv on the command
path. Use an installed Python 3.13 offline with a supplied wheel.
Verify the rows, last second of walking, closure totals and three
linked stops. Repeat the two rows on the reopened graph. The wheel
at `94975c9` also passed 65 installed tests on each of five CPython
builds. [Two clean builds](docs/installation.md#prepare-a-local-candidate)
at that commit differed in their executable UUID and signature.

Twine's strict check and these trials do not establish registry
availability. A first-time human review and trials with additional
assistant clients remain open.

### Schedule Docker after the first release

Prioritize the [official image and Compose example](ROADMAP.md#ship-an-official-docker-image)
immediately after the first Python and CLI release. The candidate and
its acceptance checks stay unchanged.

On Docker Engine 29.8.2, a Linux ARM64 development binary at `94975c9`
ran the [synthetic matrix and journeys](examples/transfer.ndjson) in a
temporary container. All five records matched the macOS ARM64 demo at
`eecec67` byte for byte. One process served [two independent clocks](docs/graphs.md#start-with-two-networks).
Health, readiness and both clock queries passed from a second container
sharing the server's network namespace. The server rejected
`Host: viafold:8787` with HTTP 403. Publishing a port on the host
loopback yielded no HTTP response.

This trial used a mounted binary. An official image, Linux AMD64,
authenticated access between isolated containers and performance
on real inputs remain unverified.

### Check dependency graphs before offline installation

The original wheel build verified the Cargo graph. A separate ZIP
build and both consumer checks accepted a changed package version,
a missing dependency or an empty CycloneDX inventory if the archive
records were rebuilt. A [reviewed graph digest](THIRD_PARTY.md#binary-distribution-terms)
now allows the same check without Cargo at installation time.

Reproduced all nine cases on copies of the macOS packages and
[checked the fix](scripts/test_notices.py) with reordered components
and different local IDs. The digest covers package names, versions
and directed dependencies. It cannot authenticate an executable.
An older rollback pair needs verification against its own revision.

### Compare the candidate files with the reviewed source

A copy of a wheel with changed Python bytes could pass the offline
probe. The standalone builder accepted a different license text,
and a ZIP with a new checksum could carry stale notices or example
inputs. Reproduced each case in a disposable directory. Require
the [reviewed bytes](scripts/package.py) before preparing or testing
the affected candidate. The earlier rollback pair keeps its own
revision and needs a separately trusted digest.

Verified [Python sources and typing marker](scripts/test_package.py),
[ZIP and notice regressions](scripts/test_cli.py), strict types,
128 script tests, offline replacement and rollback. Checksums and
source comparisons cannot authenticate an executable on their own.

### Test the first matrix with a coding assistant

[Run the Viafold skill](docs/agents.md) with a local package. Match
the README example to the tested skill, compare the CLI steps with
the ZIP and check the skill's links to the manual. The offline wheel
probe runs four Python blocks including a build and reopen. Keep
the [discovery question](docs/agents.md#measure-discovery-separately)
separate from the installation task.

One fresh Codex CLI 0.172.0 session per condition found Viafold only
with the skill installed and readable. In two separate clean projects,
with and without the skill, the wheel from `3876443` worked with uv
and CPython 3.13 on macOS arm64. Both reproduced the rows, last walk,
deadline, job counts and two GeoJSON geometries. Adding a local
`llms.txt` to a separate documentation comparison did not improve
answer coverage. These are individual trials.

Updated the GitHub description and topics. Verified 125 script tests,
strict typing, 65 installed tests, CLI and loopback agreement and
the local rollback. Public installation, discovery on other clients
and an independent first-time reader remain open.

### Identify a verified pair of local distributions

[The previous Linux build](https://github.com/ToniFdezG/viafold/actions/runs/52734278419/job/163211307168)
used an unaudited native tag. A regression test accepted that tag.
Request Maturin's PyPI compatibility and library checks, verify the
filename against every wheel tag and reject unexpected files.
A second regression caught a temporary build directory in the source
check. Keep intermediates under ignored build storage.

[Prepare the pair](docs/installation.md#prepare-a-local-candidate)
from a clean commit. Retain the SHA-256 digests and platform details
after checking the installed examples. Run the same preparation on
the target hosts and restore a compatible earlier pair.

Verified 123 script tests, strict types, the audited platform option,
local installation, replacement and rollback on macOS 26.6 arm64
with CPython 3.13. Public installation, package ownership and
publication remain unverified.

### Run the first matrix from the standalone archive

A test reproduced the missing request file in the command ZIP. A second
one accepted a modified example with matching wheel records. Require
the [reviewed example](scripts/test_cli.py) in both packages. Check
the extracted command against only the inputs in the archive and
use them again when replacing and rolling back to an older command.

On macOS arm64, ran both commands from the packaged README in an
empty directory with an empty PATH. Got 15 and 35 minutes, two missing
trips, the two-row end record and an 08:30:01 arrival in each direction.
The graph bytes remained unchanged. This used a local preview.

### Include the offline GTFS location check in both distributions

The previous executable embedded a legacy mask and could not distinguish
an unassessed stop. A regression test failed before the change.
Rebuilt the [GPWv4.11 mask](THIRD_PARTY.md#reproduce-the-mask) from the
reviewed raster and verified every cell. Across the common extent,
10,962 cells moved from sparse to populated and 6,245 moved the other
way. A cell without an estimate no longer raises a density advisory.
The [new synthetic report](tests/validate.rs) has one warning instead
of two. Compiling a graph skips the mask.

Relative to `0c6af47`, the existing diagnostics matched for all 67
earlier fixtures and eight external feeds with 35,854 valid stop
positions. On three graphs, 1,536 mixed replies matched byte for byte
with one and eight threads. Separately, 46,872 matrix cells matched at
one, four and eight threads. These checks do not imply identical
warnings in other regions.

Checked eight concurrent validators, 115 script tests, Python types,
30 matching notices, the inventory and the native payload in both
archives. Installed offline on macOS arm64, replaced the previous
command and wheel, and rolled back. Ran 39 installation tests, 26
reader tests and the local HTTP check. No registry upload.

Recorded the earlier [two-hour recovery run](docs/measurements/graph-admission.md#check-recovery-for-two-hours)
at `980f483`. All 7,680 replacement places became available. The host
also ran unrelated builds. Repeat with the selected release binary.

### Verify the notices and dependency graph of native packages

Two tests reproduced missing [binary notices](THIRD_PARTY.md#binary-distribution-terms).
Collected 76 distinct texts across 80 external packages in three native
build trees, plus the Rust 1.97.1 library report. Checked 95 component
identities and 194 edges in the wheel against locked Cargo metadata.
The platform workflow now uses `b5646b3` for the older archive because
it has its own CLI packager. Only the rollback command accepts that
earlier notice set.

Ran 113 script tests and strict Python checks. On macOS arm64 verified
wheel rendering, the 29 declared files, the identical command and
inventory in the ZIP, offline installation, replacement and rollback.
The population grid remains a separate release decision.

### Prioritize the first installable release and agent discovery

Link the [offline Python example](docs/python.md#try-a-matrix-offline)
and supported interfaces from the [README](README.md). Separate
[release checks and discovery trials](ROADMAP.md#current-priorities)
from later routing experiments, including connection scans and journey
windows. Check documentation links, diagrams, the workspace and the
two-bus demo. Public installation and agent discovery remain unverified.

### Check memory for walking and cycling with one and four workers

Compared [street surfaces](docs/measurements/surface-rows.md#project-street-destinations-from-shared-walking-labels)
at `3c244cd` and `0c6af47`. All 6,938,747,130 positions matched
including independent single-thread grids. With eight origins,
walking and cycling used 20.3–38.0% less peak RSS and 2.0–10.4%
less CPU by median paired change. On B driving CPU rose 2.5%.
With one origin walking CPU rose 1.4% on B and 0.8% on C.

Ran the demo, 767 Rust tests, strict Python checks, 106 script
tests, 38 installed package tests, 26 reader tests, offline
replacement and rollback, loopback and component coverage. LLVM
reported the same eight mismatched functions. Verified 46,872
matrix cells at three worker and chunk settings, plus native
comparisons for fixed and frequency service.

### Use vertex arrivals for street cycling

Reuse the [same two states per vertex](crates/kernel/src/street/walk/frontier.rs)
for cycling and walking. The [edge cost](crates/kernel/src/street/router.rs)
selects riding or pushing independently in each direction. Charge
the partial start and end edges using those same permissions.
Driving and bicycle access to transit still need per-edge state.

Reproduced the cost table allocation for plain cycling and compared
[seconds](crates/kernel/src/street/router/rows/tests.rs) on 2,704
pairs at four stress levels, with directed permissions, connector
states, slopes and both label widths. All 317 kernel and 72 focused
integration tests passed. Checked four surface modes against the
previous release build at 1, 2, 4 and 8 workers. Rejected 15 invalid
inputs. Kernel and example Clippy passed.

### Use the walking search directly in street rows

Share the [walking queue and labels](crates/kernel/src/street/walk.rs)
between transit access and plain street rows. Price all directed edges
only when traversal needs the complete table. Check at the final
destination, including missing links. Keep bicycle and car turn rules
on the edge search.

Reproduced unnecessary cost arrays for walking and for retained
hierarchies. Compared seconds against an independent edge search at
four policies spanning the label width change. All 315 kernel and
64 focused integration tests passed. Checked [all four surface modes](docs/measurements/surface-rows.md#run-the-synthetic-case)
with 1, 2, 4 and 8 workers against the previous release build, plus
15 invalid inputs. Kernel and example Clippy passed. A first hierarchy
build still prices all edges.

### Check simultaneous isochrones against a serial reader

Each of 100 [installed client runs](scripts/check_readers.py) checked
112 responses with eight readers, different clocks and speeds, all
four modes and twelve grid keys. All 11,200 records matched. The
[separate release comparison](docs/measurements/surface-rows.md#link-a-cold-grid-for-simultaneous-http-readers)
matched 1,296 responses on two networks. The third graph exceeds
the HTTP cell limit even at zoom 9.

All 761 Rust tests, 106 script tests, 38 installed Python tests and
26 reader tests passed. Checked 46,872 other matrix positions with
one, four and eight workers. Formatting, Clippy, strict Python checks,
demo, offline reinstall and rollback, loopback and coverage gates
passed. LLVM reported eight function profile mismatches.

### Use one row scheduler for street projections

The previous [point linker](crates/kernel/src/street/link.rs) panicked
on an impossible capacity. The [row scheduler](crates/kernel/src/rows.rs)
checks the reservation first, initializes in 64 KiB blocks and
hands out the exact final batch. A projection worker still checks
cancellation between batches of 512 points.

Reproduced the capacity overflow and checked every split at six
sizes with one, two and eight workers. Cancellation at the last
point discards all output. All 311 kernel tests, 64 focused
integration tests and kernel Clippy passed. One batch can finish
before a cancellation takes effect.

### Prepare a missing grid once for overlapping readers

A cancelled token could take a cached array. [Check it](crates/kernel/src/isochrone/linkage.rs)
on every lookup. Keep the existing nine-entry and 64 MiB
retention bounds. Wait for a matching builder without holding
the directory lock or assuming its deadline. A failed builder
releases its place.

Reproduced both the stale-token read and a lock held during
diagnostic formatting. The [eight tests](crates/kernel/src/isochrone/linkage/tests.rs)
passed 100 times with concurrent readers. All 309 kernel tests,
64 focused integration tests and kernel Clippy passed. An active
reader may hold an evicted array past the retention limit.

### Separate grid memory from repeated work

Compare [the release surface example](docs/measurements/surface-rows.md#measure-the-effect-of-worker-and-result-storage)
on three saved networks. All 4,652,955,165 positions including the
reference grids agreed across the two binaries. Eight origins
used less transit CPU and lower median peak RSS in every panel.
With one origin, transit CPU rose by 3.5–6.8%. Keep this regression
open and check the first HTTP grid separately.

All 751 Rust tests, 106 script tests, 38 installed Python tests and
25 reader tests passed. Check, demo, loopback, offline rollback
and coverage passed. LLVM reported eight function profile warnings.
Native workloads and 46,872 additional positions on the three graphs
agreed with their controls. No polygon timings enter the grid results.

### Reuse full-budget walks across surface origins

Keep one [table of stop walks](crates/kernel/src/transit/walk/grid/rows.rs)
per multi-origin query. Reserve at most 8 MiB for the slots and
reachable cells. The [propagator](crates/kernel/src/transit/walk/grid.rs)
keeps each origin's direct journeys, arrivals and transfer times
separate. Release all rows when the query ends.

All 301 kernel tests, 64 focused integration tests and kernel Clippy
passed. [Eight concurrent readers](tests/reference/surfaces.rs)
on a reloaded graph with three feeds gave 2,400 matching batches
and 800 expected cancellations in 100 rounds. The saved graph was
unchanged. Twelve readers also obtained one row from one search.
A waiting reader can still wait for one stop search to finish.

### Trace one set of contours per selected sample rank

Keep sorted percentile labels separate from the [stored grids](crates/kernel/src/isochrone/layers.rs).
Five labels used to allocate five grids for a street origin. They
now use one. The scheduled fixture uses one, two, three or four
grids for windows of one, two, four or ten minutes. Compare the
visible values when checking two surfaces for equality.

The [tests](crates/kernel/src/isochrone/surface_tests.rs) cover
203 sample counts, direct times, missing cells, seeded headways,
fares, duplicates and individual polygon calls. All 296 kernel
tests and 63 focused integration tests passed with Clippy.
The native example still matches both digests. The output owns
a separate polygon for each requested label.

### Fill matrix and surface rows in place

Give [street and transit workers](crates/kernel/src/rows.rs) one
queue of disjoint rows. Initialize the output in blocks. A test
that cancels during initialization used to touch all 2,097,152
cells. It now stops after 16,384 four-byte cells. Keep the earliest
row error, stop assigning work and discard cancelled results.

[Street queries](crates/kernel/src/street/router/rows.rs) share
the search and reduce reachable times in place. All 291 kernel
tests and 63 focused integration tests passed with Clippy. The
surface example matched the earlier executable at 1, 2, 4 and
8 workers. A single worker still owns its routing scratch.
Measure preparation, search and retained memory separately.

### Verify the minute grids before timing surface queries

Add a [repeatable native example](docs/measurements/surface-rows.md).
The street and transit digests each agreed with a single-worker
reference at 1, 2, 4 and 8 workers. Each pass checks 6,400
values, including the repeated median. Fifteen invalid inputs
failed without a result.

All 15 [street tests](tests/streets.rs) and nine [reference tests](tests/reference.rs)
passed on the original output layout. Check street cells with a
hierarchy matrix after reload and opportunity scores with direct
sums. Compare every transit cell to the independent snapshots at
three worker counts. The example verifies a synthetic network.
Resource comparisons need larger graphs.

### Stop a cancelled destination row inside the kernel

Cancelled each row from its first callback. An [ordinary matrix](crates/kernel/src/transit/matrix/batch.rs)
still reported internal success for a single destination. The
[direct path](crates/kernel/src/transit/expanded.rs) delivered
all five records and a [surface tile](crates/kernel/src/transit/walk.rs)
delivered all 160 cells. Each now delivers one and returns
`RouteError::Cancelled`. The enclosing calls already discarded the
incomplete result.

Use one [synthetic network builder](crates/kernel/src/test_support.rs)
for the tests. All 288 kernel tests, 60 integration tests and
kernel Clippy passed. One destination calculation or one walk
from a stop can still finish before cancellation takes effect.

### Check worker recovery and the cost of HTTP dispatch

[Compare the service](docs/measurements/http-workers.md) at
`980f483` with `6f8e3c8`. All 59,280 replies across three graphs
and all 2,340 replies on the small fixture matched. The initial
increases in matrix and arrival p95 on A with eight clients
changed direction in ten additional pairs. Synchronized callers
on A still took slightly longer. Measure queue delay separately
before changing admission or routing limits.

The scripts, demo and coverage gates passed with 732 Rust tests,
106 Python script tests, 38 installation checks and 25 reader
tests. LLVM reported eight functions with mismatched profile data.
Offline installation, replacement and rollback also passed. Both the
source and installed clients recovered after three injected thread
refusals in each of 64 service launches. With ordinary starts,
each upload mode completed 8,192 requests of 1 MiB from 32 clients.
The measurements cover one host.

### Distinguish a worker start failure in Python

The [HTTP client](docs/python.md#share-one-graph-across-threads)
reports `WorkerUnavailableError` on a complete worker refusal. A
503 for a full queue still has its own error. The new
[regression test](scripts/test_python_upload.py) failed before the
exception existed. All 11 upload tests passed after the change,
including partial messages and a 500 with the same body.

In a local service that refused its first three worker starts,
a one-connection pool saw three worker errors, five matching
inventories and eight successful readiness probes. Both upload
modes passed independently. With 32 simultaneous clients across
64 launches, 192 failures were reported, 3,904 replies matched
and all 128 readiness probes succeeded. No requests were retried.
The simulation covers refused starts on an otherwise healthy server.

### Return a service error when an HTTP worker cannot start

Injected three temporary start failures in a disposable build.
The former server disconnected those clients. With the new
[worker pool](src/bin/viafold/http/workers.rs) they received 503.
The next five inventory requests and all eight health probes
succeeded on both builds. A separate [handoff test](src/bin/viafold/http/workers/tests.rs)
reproduced a pending refresh taking a query's place in an early
prototype. Reserve its own slot and take admitted queries first.

All 71 HTTP binary tests and Clippy passed. The seven worker
tests also passed in 100 consecutive runs. Loopback replies
agreed during graph replacements on a three-graph service.
In 24 bursts of 512 clients, 6,144 waiting places were reused.
All 512 matrix streams completed during 32 shutdowns on macOS.
Refusal was simulated at the thread factory without exhausting
system resources.

### Compare worker availability and normal operation

[Four HTTP workers and 32 clients](docs/measurements/worker-availability.md)
returned 31,344 matching responses on three graphs, including the
reversed comparison and two simulated resource limits. Check a
further 2,340 replies on a public example. Compare 8,256 journeys,
1,152 streamed matrices and three native strategies. With all extra
thread starts refused, the paired p95 increased by 44–69%. The
normal path still needs investigation on B. In two comparisons
both the p95 for individual journeys and the CPU cost of parallel
time windows increased. The change in HTTP p95 on A did not repeat.

Local checks passed with 724 Rust tests, 105 script tests, Python
type and style checks, 38 installed tests, 25 reader tests, HTTP
and CLI agreement, offline upgrade and rollback, coverage and
the demo. The eight LLVM profile warnings remain.

### Finish independent jobs on a refused thread start

Reproduced a panic on a refused auxiliary thread. Retain each state
until a thread claims it. [Stop spawning](crates/kernel/src/sys.rs)
on the first refusal, collect the started jobs and finish the
remainder in order. Never replay a failed job. Decouple concurrent
calendar readers from the number of auxiliary workers.

The kernel passed 286 tests and Clippy. In two private builds the
thread factory returned a temporary error either immediately or
after one successful start per group. Both passed 281 kernel and
54 integration tests. Each matched 46,872 positions in three worker
and chunk configurations across three graphs, including 16,740
missing values and 729 zeros. These are simulated refusals.
HTTP worker creation is a separate operation.

### Check recovery across 120 cycles on three graphs

[Two runs](docs/measurements/graph-admission.md#check-recovery-for-two-hours)
covered two hours of burst and idle cycles each. Both returned 22,080 matching
replies and 720 successful probes, with 1,080 expected refusals. Each reused
7,680 waiting places. Every idle sample had a single thread and one listening
socket. Other work, sleep and deliberate pauses limit timing comparisons.

### Compare scheduled fare batches under concurrent load

Add a [repeatable crossing timetable](scripts/make_schedules.py),
a [Rust reader](examples/measure_schedules.rs) and a CI check against
individual calls. The [comparison](docs/measurements/scheduled-fares.md)
verified 1,310,256 synthetic and 4,432,320 priced network cells across
both revisions, including repeats. Also compare 23,328 unpriced cells,
three native strategies, worker and chunk changes and 5,184 journeys.

Eight readers running nine priced queries saved 12.1–16.6 MiB of
peak RSS on the three networks. The one-reader median on C rose
by 0.06 ms over longer batches. Rechecking p95 on A and rotating
price caps on the synthetic grid changed the direction of some
differences. Keep those checks open for a second host.

Local checks passed with 721 Rust tests, 105 script tests, Python
type and style checks, 38 installed tests, 25 reader tests, HTTP
and CLI agreement, offline upgrade and rollback, coverage and
the demo. LLVM reported eight profile mismatches as before.

### Keep scheduled fare offers in worker-local rows

A [trip index](crates/kernel/src/transit/mcraptor/scheduled/offers.rs)
identifies a row only after a boarding at the last visit to
the stop. Store the first fare in the row. Preserve all
incomparable fares until the pattern ends. Release oversized
lists and recheck both the rank and active prefix on reuse.

Compare 20,480 [decisions](crates/kernel/src/transit/mcraptor/scheduled/offers/tests.rs)
with the unpruned histories. Check cancellation while scanning
offers and resetting slots, the kernel suite, Clippy and Rust
documentation. The index and row storage remain private to a
worker. Measure process memory separately from list capacity.

### Read scheduled fare clocks directly from the graph

Keep active trip ranks and one [running maximum](crates/kernel/src/transit/mcraptor/timetable/departures.rs)
per position through each group of four before the last group.
Check up to four departures in the candidate group. Verify a
previous boarding against the current position. Stop during
preparation and long repeated boardings. Check the first later
arrival before discarding an already dominated rider.

Compare 15,625 short orders, different tail lengths and the
integer clock extremes with literal boarding. Verify the
[chronology error](crates/kernel/src/transit/mcraptor/scheduled/tests.rs)
before and after the change. Kernel tests, Clippy and Rust
documentation passed. Measure concurrent queries separately.

### Compare scheduled fare boarding with the original scan

Check [2,016 draws](crates/kernel/src/transit/mcraptor/scheduled/tests.rs)
before percentile reduction. Compare every stop with a fresh
scan that boards the first qualifying active trip in pattern
order. Reuse the optimized worker across seeds, caps and access
points. Cover four schedules and a constructed timetable with
ties, overtaking after boarding and a skipped pickup. The two
paths share fare rules and departure sampling.

### Compare sparse and complete price tables under load

Run the [new example](examples/measure_fares.rs) against both
revisions in [isolated build directories](docs/measurements/fare-policies.md).
All 235,008 synthetic matrix entries and 14,688 journey checks
matched. Check one and eight readers, reversed rule order and
missing results. For a single price on three larger graphs, all
139,968 matrix entries and 5,184 route replies matched. Total
setup took longer even though the measured price conversion
and lookup took less time. Recheck timetable costs and the
higher journey p95 on B.

### Prepare fixed decimal fares without temporary text

Separate [pattern resolution and bounds](crates/kernel/src/fares/prepare.rs)
from [policy number conversion](crates/kernel/src/fares/numbers.rs).
The tests compare float bits and cents at all 10,000 decimal
ties and both adjacent doubles at six scales. An additional
local replay against `6ffe01f` matched 6,999,524 finite inputs,
including count errors. Very small and large magnitudes keep
the general-format text path.

### Interrupt fare preparation before the first origin

Pass the caller's token through [validation](crates/kernel/src/fares/validate.rs),
route lookup, conversion and passenger bounds. Reuse the type
index from validation. A regression consumed all 768 discount
rows after cancellation on row two. Both layouts now return
`Cancelled` in the first 256 rows. Check a deadline before
reading the rules and repeat with a fresh request. Sorting
sparse rows is still a single operation between two checks.

### Generate transfer prices without splitting names

Three regressions covered an ampersand in a type name and
two policies that failed in crowded buckets. Keep identity
separate from [display order](crates/kernel/src/jcompat.rs)
and [support starting without discounts](docs/advanced.md#start-with-no-transfer-discounts).
Compare 18 sizes with literal bucket growth and round-trip
names through the archive. Check the exact byte limit and
4,096 types without a square. The default 64 MiB generation
limit covers rows and their name bytes only. The caller can
supply a different budget.

### Apply the same charge during routing and reconstruction

Move three copies of the boarding logic into [one calculation](crates/kernel/src/fares/boarding.rs).
Update the cumulative price once per boarding and avoid collecting
the preceding rides for every leg. [Replay 92,160 prefixes](crates/kernel/src/fares/tests/replay.rs)
against independent integer charges before and after the change.
Check caps, unlimited transfers, direction, same-route restrictions
and the second on either side of expiry. Linked, native, reference
and service tests passed. The sampler still treats the first
boarding specially when comparing transfer allowances.

### Size the transfer table from the supplied fare rules

A regression with 256 types and one discount used 1,048,576
bytes for cells alone. The prepared sparse [table](crates/kernel/src/fares/discounts.rs)
uses 2,064 bytes on a 64-bit target. Compute the overflow bound
once per calculator. Check both layouts against literal assignments
and 66,001 types with just two directed pairs. The kernel suite,
[cent boundaries](tests/native/fare_feeds.rs) and independent
matrix tests passed. These sizes exclude temporary allocations
and the starting policy, which still lists every pair by default.

### Resolve identical route keys in more than one GTFS feed

Two regression fixtures reproduced a generated price table that
failed its own validation. [Match repeated keys by feed](docs/advanced.md#set-fares-across-feeds)
and keep one shared row for older policies. Check both discount
calculations, archive columns, two-way transfers at the cent
boundary, reload, cancellation and eight concurrent readers.
[Native examples](tests/native/fare_feeds.rs), service and reference
tests, kernel doc tests and Clippy passed. A reader must understand
the feed column to preserve scoped prices. The starting policy
still assumes a generic discount across operators.

### Compare the first and repeated fare windows

[Repeat the same panel](docs/measurements/fare-rounds.md) on
`16cdc15` and `9926523`. All 139,968 positions matched. With
eight readers the priced p95 and peak resident memory fell on
all three networks. The median rose slightly on one. On B
setup alone required another 0.5 MiB. Check the effect on
short-lived searches on a second host before generalizing.

### Stop a fare search at the last allowed boarding

[Two regressions](crates/kernel/src/transit/mcraptor/tests.rs)
cover the maximum ride count and the last valid clock second.
Adding one to the ride count overflowed. A [one-ride query](crates/kernel/src/transit/speed/tests.rs)
also prepared one of eight station rows unnecessarily. Compare
the current round directly and skip the last transfer pass when
clock arithmetic permits. All 253 kernel tests and seven
examples passed. Multi-feed fare policy generation still needs
a separate check for duplicate keys.

### Allocate fare lists only for reached stops

Keep the original trip index and an arrival bound per active
frequency template. [Workers reuse the storage](crates/kernel/src/transit/mcraptor/bags.rs)
of reached stops, including across origins. Release larger lists
on reset. [Compare 4,096 insertions](crates/kernel/src/transit/mcraptor/bags/tests.rs)
and check reuse after cancellation, changes of fare cap and
reordered stops. All 251 kernel tests and seven examples passed.
There is no cap on feasible states within the current draw.

### Interrupt a long fare round

The [one-boarding regression](crates/kernel/src/transit/mcraptor/frequency/tests.rs)
read all 768 periods after cancellation at the first one. Return
a typed cancellation within the first block of 256. Check the same
token while selecting trips, handling riders, walking to other
stops and drawing offsets. [Seeded draws](crates/kernel/src/transit/raptor/preparation.rs)
matched a scalar generator. All 66,764 native positions per
strategy matched across 156 comparisons. A single fare list
update can still finish before the next check.

### Check cancellation after delivering the last draw

A [one-draw test](crates/kernel/src/transit/mcraptor/frequency/tests.rs)
cancelled the operation in its last callback and the internal
router still reported success. Check the token on return. Move
the private round buffers outside the draw loop and use the
[common bit set](crates/kernel/src/transit/bitset.rs). Copy the
original transfer marks before adding destinations. A long
round can still delay cancellation.

### Check frequency boardings against earlier riders

The [fare search](crates/kernel/src/transit/mcraptor/frequency.rs)
checks each template's own periods. Keep the general scan for
unsafe clock comparisons and skip dominance when fare arithmetic
could wrap. [Tests](crates/kernel/src/transit/mcraptor/frequency/tests.rs)
compare 960 combinations with individual vehicles and each stop
of each draw on three synthetic networks. The extra template
bounds cost memory, especially across simultaneous readers.

### Measure fare preparation separately from routing

[Compare the same fare matrices](docs/measurements/fare-tables.md)
on `2cab58e` and `16cdc15`. All 116,640 values matched with
and without fares. Synthetic loop preparation improved. On one
graph a lower median coincided with a higher single-reader p95.
Track boarding and alighting on frequency patterns separately
before changing the fare scan.

### Find repeated stops in two passes

Move [fare table preparation](crates/kernel/src/transit/mcraptor/timetable.rs)
out of the boarding loop module. Share immutable clocks across
origins and release the temporary marks before routing. Check
[5,461 short sequences](crates/kernel/src/transit/mcraptor/timetable/tests.rs),
a longer loop, four service masks and arrivals that decrease across
a block boundary. Cancellation remains cooperative. A single
allocation or a search within a round can still delay it.

### Check latency before and after the first matrix row

[Compare interruption during preparation](docs/measurements/disconnect.md#stop-while-selecting-the-timetable)
on `4581cef` and `2cab58e`. All 13,824 replacement inventories
and 432 surrounding matrices matched. Check 5,760 journey replies,
30,420 completed HTTP calls and 12,672 replies in the repeated
mixed test. Wide bursts used less CPU. Mixed p95 varied with
the graph and with repeated runs of the same version. Repeat on
a second host before setting a performance budget.

### Stop a cancelled request during timetable selection

A cancelled matrix could still build its draw plan. Check before
[preparing a timetable](crates/kernel/src/transit/raptor/selection.rs),
inside the trip and pattern scans and during [link selection](crates/kernel/src/transit/links.rs).
Skip headway validation only where verified graph flags rule out
frequency service. [Tests](crates/kernel/src/transit/raptor/preparation.rs)
interleave active and inactive calendars, fare policies, repeated
departures and cancelled readers after a reload. One long pattern
or sort can still delay cancellation.

### Check recovery and completed calls independently

[Measure the first and last replacement](docs/measurements/disconnect.md)
after dropping all clients on `e599bae` and `4581cef`. Verify 14,688
inventories and 648 complete matrices around the interruptions.
All 21,060 additional HTTP replies matched. The benefit varies
with the time of the disconnect. One network still spent several
milliseconds on preparation. Completed wide walks used 1.4–2.6%
more CPU in a serial stream. Measure both costs on the next change.

### Measure the return of all HTTP workers

Add a [disconnect test](docs/measurements.md#reclaim-every-worker-after-a-disconnect)
to the existing HTTP driver. Withhold all replacement bodies until the
last HTTP 100. Verify each inventory reply and replay the initial serial
workload. Bound request bytes, socket counts and delay. Check refusal,
timeout, changed results, unsupported options and the installed service.
The synthetic workload checks capacity and response integrity. It can
finish before the client closes a socket.

### Interrupt a walk after a worker claims an origin

A [batch test](crates/kernel/src/transit/matrix/batch.rs) reproduced
a cancelled worker filling its memo before the next check. The caller
already discarded the result. Check before reading an existing row
and [between groups of street edges](crates/kernel/src/street/walk/frontier.rs).
Clear pending entries on interruption. Reuse [one access routine](crates/kernel/src/transit/matrix/access.rs)
and per-worker buffers for both matrix views. [Expanded results](crates/kernel/src/transit/expanded.rs)
preserve distinct errors for cancellation and invalid records.

Verify positive and negative cache hits, priced and unpriced searches,
a shorter subsequent walk with both queues, the native comparisons,
workspace checks, demo and the installed client. This is cooperative.
A single lookup, vehicle search or timetable setup can delay recovery.

### Measure concurrent point searches

[Compare origin walks](docs/measurements/point-access.md) between
`ae35f1d` and `e599bae`. Check 66,764 native percentile positions,
432 stream matrices and 60,660 HTTP replies on three networks.
Measure temporary allocations separately from CPU, peak RSS and
latency. For simultaneous wide walks the peak fell by 15–21% and
p95 by 10–11%. Under mixed traffic one network still had a higher
p95 with eight clients. Repeat on another host before generalizing.

### Reduce temporary storage and queue work during point access

Share [street relaxation](crates/kernel/src/street/walk/frontier.rs)
with the distance search. Store exact walking seconds in 256-byte
blocks when all costs fit below the unreachable marker. Keep full
costs for wider limits and outlying endpoints. Reuse pending slots
in [one queue per worker](crates/kernel/src/street/walk/pending.rs).
Check the transition in either direction of a split, connector states,
stale entries, tied keys, repeated blocks, clearing pending edges and
the last possible second. Cross-check native runs, 46,872 positions
under changing thread and chunk limits, workspace tests, documentation,
demo and the installed client. This changes temporary state only.
Retain timing and process memory comparisons separately.

### Exercise walking limits in the native comparison

Add [a four-thread workload](examples/wide-walks.json) to the
[comparison procedure](docs/measurements.md#compare-native-routers)
and CI. Check the original defaults, fares and 120-minute walks on
the scheduled and frequency fixtures. Compare walking times with
the edge search on both sides of 65,535 seconds. Test the exclusive
horizon and repeated origins before changing label storage. These
fixtures measure correctness. Time larger graphs separately.

### Check large matrices under changing demand

[Compare the shared queue and three caller limits](docs/measurements/work-admission.md)
with the driver at `b9632e1` and the HTTP server at `ae35f1d`. Check
196,608 scheduled arrivals. All 157,446 completed replies and 3,072
additional checks matched. Report 11,723 refusals and 27,439
requests skipped by callers. Under heavy load a weighted limit
improved total deadline coverage but allowed 232 consecutive misses
on one matrix shape. Keep these limits experimental. Run the
workspace checks, demo, Python checks, documented commands and
link checks. Verify that the release HTTP binary matches the one
used for the trials.

## 2026-12-29

### Split the admission wait from the rest of each reply

[Repeat the paired test](docs/measurements/graph-admission.md#separate-admission-from-routing)
on three graphs with 24 clients. Verify 24,576 mixed calls and
98,304 inventory requests. Separate the wait for HTTP 100 from
upload, processing and verification. The direction of the mixed p95
change varies across pairs. The inventory control does not explain
the increase seen in the earlier run. Check the distributions,
response digests, links and diagrams.

### Bound submitted work when replaying an HTTP workload

[Count outstanding calls, endpoints or pairs](docs/measurements.md#limit-the-work-in-flight-at-the-caller)
before sending a fixed-rate workload. Charge each supplied time.
Reject unsupported shapes and individual charges that exceed the
budget before launching a server. Track skipped calls separately
from server refusals and measure consecutive missed deadlines in
schedule order, including for the largest requests.

[Test out-of-order replies](scripts/test_http_work.py). Check types,
formatting, serial and recovery references, and the five-line
loopback example with four limits and an uncapped run. Check the
250,000-call bound with synthetic samples. Build timing distributions
one group at a time. The counts describe request sizes. Server limits
and defaults are unchanged.

### Compare the cost of the new queue on equal work

[Repeat the paired runs](docs/measurements/graph-admission.md#return-a-waiting-place-during-assignment)
at `92b1998` and `ae35f1d` with 24 clients on three independent graphs.
Match 49,152 timed calls and 864 startup checks. Median CPU and peak
RSS changed by less than 1%. Record the 5.8–6.4% rise in median p95
and its variation across pairs. Keep tail latency open for profiling.
Check the measurement tables, local links and diagrams.

### Return a waiting place when a worker is assigned

A Linux package check received a busy response with 32 callers for
eight workers and 24 waiting places. Reproduce a [false refusal](tests/support/http_admission.rs)
before the next poll, both with and without a graph limit. The earlier
implementation acquired the worker while keeping a waiting place.
[Assign both active slots and return both waiting places together](src/bin/viafold/http/admission.rs).
Keep one ticket per waiter and select the oldest eligible caller.
The Linux trace does not show the internal queue state.

Compare 50,000 arrivals and cancellations with a [linear scan](tests/support/http_admission_model.rs).
Check 8,192 calls across four runtimes, the 65,535-place bound and
32 shutdowns. Verify every response in 128 repetitions of the installed
32-client, 64-call, 1 MiB upload check per transfer mode on macOS.
Run the workspace checks, demo, Python checks, wheel rollback, loopback
and [large queue](docs/measurements/graph-admission.md#exercise-a-full-queue)
checks. Keep the existing connection, queue and time limits.

### Reproduce overload and recovery on independent graphs

[Compare the admission policies](docs/measurements/graph-admission.md)
against 147,456 scheduled calls across three graphs and 55,296 on
one active graph at a time. Verify each completed response. Track
late replies, server refusals and missed sends separately. At 288
calls/s a cap of three workers per ID improved overall deadline
coverage but reduced timely replies on the busiest graph. Keep it
optional. Check the [disconnect fix on equal completed work](docs/measurements/graph-admission.md#verify-the-change-on-equal-completed-work).
All 49,152 timed calls and 864 initial checks matched. Peak RSS
medians rose by less than 2 MiB. Timing varied across pairs.

[Repeat 24 bursts of 512 waiting clients](docs/measurements/graph-admission.md#exercise-a-full-queue)
with synthetic networks. Reuse healthy sockets after reproducing
client port exhaustion. Replace all 6,144 abandoned uploads.
Check odd queue sizes, early bytes, invalid test limits, the Python
tools, both server modes, local links and diagrams. Retain the
shorter two-burst exercise in CI.

### Return a queued place when an uploader disconnects

Hold both workers, disconnect half the callers awaiting HTTP 100
and try to reuse those places before releasing a worker. The old
server still counted all 16 disconnected sockets after one second.
An unpolled request body had kept its handler alive.

Watch for a [TCP close](src/bin/viafold/http/transport/upload.rs)
while admission is pending. Reuse the same descriptor and task.
Check that a queued upload can close, a replacement can finish
and a byte sent before permission reaches the parser unchanged.
When data is already waiting in the socket, stop watching instead
of looping on that byte. The original queue deadline still applies.

Check the workspace, Python readers, offline installation and rollback.
Drain 512 matrix streams over 32 shutdowns. Repeat eight cycles of
three 512-place bursts in one process. Reuse 6,144 abandoned places,
verify 12,480 replies and check the listener and thread count after
each idle interval. Keep the existing clamp on waiting time.

### Limit concurrent and queued calls on an independent graph

Keep [per-ID admission](docs/graphs.md#limit-requests-per-graph)
outside replaceable revisions. Acquire a graph slot before a worker.
Use one deadline and count waiters against both limits. Skip a busy
ID during refresh. Preserve the shared defaults when the setting is
absent. Reproduce an explicit null disabling a limit and reject it,
positional pairs and invalid bounds at startup.

[Test queue order, cancellation and release](tests/support/http_admission.rs)
before, at and after a wait deadline with a paused clock. Stall two
uploads and queue three requests on one ID while verifying matrices
and journeys on two others. Check refusals and recovery from the
installed Python client. Repeat the 53 HTTP tests 32 times and run
the full workspace, demo, package checks and loopback tests.

These controls limit requests. They do not guarantee fairness or
set CPU and RSS ceilings. A separate TCP test found that callers
disconnecting before upload can still occupy a waiting place until
the server polls the body or the queue deadline expires.

### Verify the Python project page from the wheel

Give the package its own [description](python/PYPI.md), metadata
and pinned examples at `270a3d1`. Render METADATA with PyPA's
readme-renderer 46.0 and verify the resulting structure, links and
code. Use the local wheel with `uv add` and check its example, the
line closure and a local build in an isolated installation. Preserve
offline upgrade and rollback checks and the registry upload guard.

Verify formatting, strict typing, 89 script tests, workspace checks
and the demo. Check the installed package and readers on CPython 3.11
through 3.14 and free-threaded 3.14. Under free threading, 24 readers
matched 6,144 replies across three graphs with 492 additional interrupted
reads. No idle socket remained after closure.

Inspect local Chromium previews at widths of 320, 390 and 1,360 pixels,
with and without images, using the Warehouse description styles and
a simulated dark theme. Shorten lines and badges after the first pass.
The local preview does not exercise the live image proxy. Repeat on
a release candidate with a first-time reader before signing off.

### Trace the transfer example from its inputs

Use the [two layouts](docs/first-journey.md#build-one-graph) to show
the 121 crossings, two trips and three links between stops and streets.
Compare both with the graph inventory and the route. Recompute the stop
positions from GTFS in [independent checks](scripts/test_diagrams.py).
Verify all 24 diagrams, both palettes, Python formatting and strict
types. Inspect the wide and narrow figures in a browser. The lines show
the order of stops. No vehicle shapes are inferred. Run the
[analysis example](examples/analyze_transfer.py) from a fresh directory
and check its contours, passenger loads, peak fleet and Parquet rows.
Keep the matrix example within 33 columns for phone screens.

### Bundle the Python transfer example

Make the [first matrix](docs/python.md#try-a-matrix-offline) available
in an installed wheel. Reuse a single temporary graph for both
departures and the route. Ship the synthetic street grid, scheduled
feed and [their notices](python/viafold/_example_data/NOTICE.txt).
Regenerate both inputs and compare their bytes with the fixtures
and wheel. Check cleanup on a failed build, nested contexts and
early exit.

Pass workspace checks and the demo, Python formatting and strict
types, 84 script tests, 37 installed package tests and 24 reader
tests. Verify the empty-directory example, local loopback, offline
replacement and rollback on macOS ARM64. The platform CI checks
other native packages. Registry publication remains disabled.

### Share Python connections across graph IDs

Use one [bounded pool](docs/python.md#select-independent-graphs)
for direct and confirmed uploads. Carry selection on every request.
Probe a named revision without loading it. Separate graph capacity,
selection, snapshot, admission and transport errors. Check process
ownership again after encoding user-supplied mappings.

Pass Python formatting, strict typing, 84 script tests, 32 installed
package tests and 24 reader tests. Run the operator example and
repeat [the installed graph tests](scripts/check_readers.py) twelve
times. With the [three independent graphs](docs/measurements/independent-graphs.md)
and 24 threads, compare 6,144 completed responses with serial calls.
Close 492 partial readers. All active counts and sockets are released
at exit in both upload modes. The fork test simulates a changed PID.
The pool bounds one client process. Server limits apply across clients.

### Compare concurrent deployments and isolate rebuild differences

[Measure independent, shared and merged graphs](docs/measurements/independent-graphs.md)
at `6da4287`. Check 61,440 warm and 540 initial responses against
serial references. Separate a network-wide frequency indicator from
the cell results. On three graphs, pooling improved throughput and
combined peak RSS. CPU rose 13.9% and two graphs had a higher p95.

Trace rebuild differences through four earlier importers, using the
same query binary. The direction and landing changes explain all 108
changed responses. Check 2,560 further warm replies at `74f8a94`.
In four paired eviction trials, unexpected cold IDs fell from 68
to zero. Repeat cancellation and replacement with three pinned
matrices, checking each against the original file. Keep per-graph
waits and sustained arrival rates open.

### Preserve spare capacity during graph eviction

A constrained three-graph replay exposed a refusal during concurrent
cold loads. While releasing an idle graph, a new reader temporarily
held every available byte. Two [controlled interleavings](src/bin/viafold/http/graphs/tests/mod.rs)
reproduced the loss of free capacity before the fix. Spend only the
shortfall after transferring the evicted reservations. Keep their
full cost until the last allocation is released.

Repeat 18 directory tests 32 times, including eight simultaneous readers
rotating among three files. Check real loopback selection, cancellation,
previous readers across replacement and subsequent reload. Insufficient
space still refuses work. Graph memory remains an operator reservation.

### Serve independent graphs on a shared listener

[Select a configured graph by ID](docs/graphs.md) before admission.
Pin one immutable view through the response producer. Coalesce
cold loads and keep the last valid graph on refresh failure. Share
routing threads, charge application buffers and reserve query, load
and resident bytes. Evict idle revisions in order of last use. Keep
configured prediction clocks across eviction.

Pass 637 workspace tests, the demo, the minimal build, Python checks,
79 script tests and both loopback checks. Repeat the 15 directory
and request tests 32 times. [Compare 576 concurrent requests](scripts/check_graphs.py)
with the isolated servers and CLI on three synthetic networks.
Exercise two time zones, changed schedules, a broken update,
cancellation and refusal under pinned readers. Run the operator
example and verify both UTC dates.

Reservations require workload measurements and external process
limits. Saturation can delay refresh. A request still uses one graph
and one agency clock.

### Pin an open graph through replacement

[Check the size and header](docs/installation.md#pin-an-open-graph)
on one regular file and decode the same descriptor. Share length
checks across bytes and streaming loads. Preserve the format and the
existing API. Verify [same-size replacements, corruption and byte limits](crates/kernel/src/saved/tests/file.rs)
with the previous reader still alive.

Pass the workspace checks, 619 tests, demo and three repetitions of the
native matrix and fare comparisons with scheduled and frequency service.
Check both graph formats. The byte limit covers saved input. Decoded
tables, load buffers and indexes require separate reservations.
Header matching assumes a trusted publisher and immutable files.

### Share routing capacity across Rust engines

[Assign one budget](docs/installation.md#share-capacity-across-networks)
to independent networks and subsequent realtime views. Preserve the
per-engine constructor and keep admission with the caller. Three
concurrent reservations share eight threads in grants of three, three
and two. Eight callers alternate scheduled and frequency matrices
without changing any output.

Pass workspace checks, 616 tests and the demo. Repeat the 11
[reservation tests](tests/support/parallelism.rs) 32 times, including
cancellation, sink failure and unwinding. File loading and calls
through the raw kernel remain outside this budget.

### Check both Rust source packages before distribution

[Build the paired archives](docs/installation.md#verify-the-rust-packages)
from tracked sources. Pin the kernel version and verify each package's
source files, notice set, lock and manifest. Run the tests on the
extracted sources, install in a fresh directory and check the synthetic
transfer with an empty executable search path. Reject extra entries,
links, missing notices, version drift and removed upload guards.

Pass workspace and demo checks, static Python checks, 79 script tests
and the offline preview install. Keep both packages unpublished and
resolve the kernel locally. Record [platform verification](docs/installation.md#platform-scope)
for offline wheel and command replacement on three systems. Registry
resolution and signing remain open.

### Vary HTTP demand and disconnect during active replies

[Compare the deadline correction](docs/measurements/http-recovery.md)
at `0ebc8a1` against `2e74c9b`. Verify 13,824 warm replies and
432 serial ones. Mixed p95 fell with 32 clients, while B's p99
rose from 2.33 s to 2.42 s.

Offer 49,152 varied requests. All 40,608 completed replies matched.
8,544 received explicit refusals. All 582 late responses were matrices
on B. Run 32 clients with another 384 interrupted reads. Check 6,144
complete replies, 1,354 probes and 24 replies after recovery. After
12 idle seconds each server returned to one thread and one listener.
Idle RSS on B stayed 41.69 MiB above startup. A disconnect cannot
measure how much computation was cancelled.

### Enforce HTTP deadlines when the event loop resumes

Reproduce three late successes with a paused clock. Reject an
[expired wait](tests/support/http_admission.rs) before reading a body
and a [late upload](tests/support/http.rs) before decoding it. Check a
[stalled socket](src/bin/viafold/http/transport/tests.rs) before either
write method can emit bytes. Verify the last millisecond before each
deadline, equality and one millisecond after it, including the next
waiter and reuse of the worker.

Pass the workspace checks, 613 tests, the demo, HTTP-only tests,
a build without default features and the loopback client. Keep
[build outputs separate](docs/measurements.md) across checkouts
after detecting reused test binaries during the comparison.
Timeouts still depend on the event loop to deliver the failure.

### Compare HTTP queues at the same arrival rate

[Offer 64 to 512 calls per second](docs/measurements/http-rate.md)
with 32 clients on three graphs. Across 200 processes, all 213,687
completed calls and 2,400 serial checks agreed with the reference.
Of 430,080 scheduled arrivals, 207,009 finished within 250 ms.
Count unsent calls and explicit refusals separately.

At 256 calls/s, allowing 24 requests to wait one second on B
produced 127 timely replies out of 6,144, compared with 2,408 with
immediate refusal. On C, eight places increased timely replies
from 3,624 to 4,442. Repeat one-minute runs on B after observing
delayed dispatch. Keep both observations, CPU, peak RSS and recovery
times. These repeated calls share warm indexes. Keep waiting opt-in.

### Count all HTTP arrivals against a caller deadline

[Schedule requests independently of responses](docs/measurements.md#schedule-arrivals-at-a-fixed-rate).
Limit outstanding calls to the connection count. Separate late
dispatch, client saturation, busy replies and late completions.
Check every answer with the original serial pass and run a fresh
pass after draining. A caller budget does not cancel in-flight work.

The [tests](scripts/test_http_rate.py) exercise the exact deadline,
a stalled client, failed transport and a change during recovery.
Checked strict Python, 76 script tests, the workspace, demo and
synthetic HTTP runs at 500 and 10,000 scheduled calls per second
with one to 64 clients. CI checks the answers without a timing gate.

### Package and verify a standalone command

Build a [CLI ZIP](docs/installation.md#build-a-command-archive) from
the same reviewed wheel. Check all files against their wheel entries
and keep the license list exact. A regression test caught a missing
check that could have dropped a notice from another revision. Check
the checksum and entry list before installing into a fresh directory.

Clean macOS ARM64 builds from `5201703` and `83d3407` passed the
standalone and offline Python checks, including switching back to the
earlier build. Both use the same graph with an empty consumer PATH.
The archive checks, 68 script tests and strict Python passed.
The [platform workflow](.github/workflows/platforms.yml) repeats
the checks on three runner images without publishing. Registry
selection, signing and distribution remain separate.

### Compare the cost of confirmed uploads

The [installed client measurement](scripts/measure_uploads.py)
uses fresh processes and one immutable JSON body. On macOS ARM64
all 129,024 calls matched the serial check. At 32 clients the
[repeat](docs/measurements/python-readers.md#confirm-large-uploads-from-python)
showed a higher median and a lower p95 at every size. The check
excludes Python request encoding and the routing workload.
Keep confirmation optional. CI checks the 1 MiB boundary.

### Recognize a refusal during an HTTP upload

An occupied server can close its socket before a large write
completes. In one macOS ARM64 check the client saw a transport
error in 766 of 768 such calls. Inspect the buffered response on
the same socket after a broken pipe or reset. Report a busy server
only for the complete fixed response with unambiguous headers.
[Wait for permission](docs/python.md#wait-before-uploading-a-large-request)
to avoid sending the body of a refused request. Both paths use
the same [admission checks](python/viafold/_admission.py) as the
load driver.

[Protocol tests](scripts/test_python_upload.py) cover missing
sockets, post-admission failures, incomplete replies and conflicting
headers. All 1,248 refusals in each mode were recognized on a repeat.
Other systems may discard unread response bytes on a reset. Treat
an uncertain response as a failed transfer. No implicit retries.
The installed client and the [example](docs/python.md#wait-before-uploading-a-large-request)
passed on Python 3.11, 3.13 and 3.14. Also checked 610 workspace
tests, the demo, strict Python, 63 script tests and loopback load.

### Compare bounded waits at 16, 32 and 64 clients

[Repeat the same six calls](docs/measurements/http-admission.md) on
three graphs with eight workers. All 78,000 warm and serial HTTP
replies matched the stream. At 32 clients, 24 waiting places removed
9,705 refusals and reduced p99 in all groups. The median request
took about twice as long. At 64 clients, 56 waiting places left
41 refusals in two runs. Keep waiting off by default.

The [probe](docs/measurements.md#measure-time-to-admission)
separates time up to permission to upload from total latency on the
same requests. These clients wait for a reply before sending again.
Fixed-rate arrivals and large rejected bodies need separate checks.

### Time admission before sending an HTTP body

Add a [separate measurement](docs/measurements.md#measure-time-to-admission)
for callers that wait for permission to upload. Include all attempts
and backoff. Fail on [incomplete or ambiguous replies](scripts/test_http_admission.py).
A final error after admission cannot trigger a retry. The ordinary
client still sends its body immediately.

Verified 960 completed synthetic queries with 32 or 64 clients and
one, eight or 24 waiting places. The 58 script tests cover separate
operation totals, handshake framing and comparisons across settings.
The handshake adds a round trip. The measured wait includes client
work and transport.

### Separate waiting capacity from routing capacity

Add an explicit limit on pending HTTP requests when a queue timeout
is set. Keep both existing defaults. Share the [measurement
settings](scripts/http_limits.py) between the two load drivers and
reject incompatible groups before launching a server.

[Paused-clock tests](tests/support/http_admission.rs) cover queue
order, cancellation and reuse for wider and narrower queues. The
[socket check](scripts/check_http.py), installed pool, 610 workspace
tests, demo, feature builds and Python checks passed. Eight runs of
the [32-client example](docs/measurements.md#compare-a-bounded-wait-with-immediate-refusal)
matched all 1,280 warm responses without retries. More waiting
places can increase latency under sustained demand.

### Exercise offline wheel replacement and rollback

Added a [consumer check](scripts/check_wheel.py) for a disposable
project with a tool-free PATH. Two preview builds can have the same
name. Reusing the same source path triggered a lock hash mismatch.
Keep each wheel under its own digest. Check all Python sources,
the type marker and the executable after every switch.

On macOS ARM64, Python 3.11, 3.13 and 3.14 reproduced the two matrix
rows, deadline and isochrones with the same graph through replacement
and rollback. The workspace, demo, Python checks, wheel and installed
tests passed. The [command checks](scripts/test_package.py) cover
Windows names and POSIX execute permissions. A synthetic archive
cannot establish that a native Windows build runs. The preview
upload guards remain enabled.

### Let active HTTP responses finish on shutdown

The server closes its listener on a stop signal, gives each
connection a chance to finish the current request and applies a
single deadline to the [whole service](docs/http.md#stop-a-server).
A first test exposed an incomplete header consuming the entire
shutdown period. Track the first completed head before asking the
HTTP connection to finish.

Checked partial headers, a pipelined second request, an upload in
progress, a timed-out drain and keep-alive closure. Verified SIGINT
and SIGTERM on loopback. In [32 shutdowns under load](docs/measurements/concurrent-routing.md#verify-shutdown-with-pending-uploads),
all 512 active or queued matrix streams matched the CLI. Added the
multi-client case to CI and checked both HTTP scripts with strict
Python types. The workspace, feature combinations, demo, installed
Python tests and license checks passed. A forced stop can still
truncate a stream. The Python owner on Windows terminates its child
immediately.

### Check graph readiness without taking a worker

Added a [readiness probe](docs/http.md#check-readiness) that tries a
read lock once and checks the same timestamps as a query. An expired
view produces a fixed 503 response. The health endpoint remains
available. Neither probe holds a graph reference after returning.

Reproduced the missing endpoint on an expired fixture. Checked
publication, ordinary and queued saturation, local-only headers,
snapshot replacement and cache directives on loopback. Three runs
with 32 clients verified 6,144 probes and 12 inventories through a
[failed refresh, expiry and recovery](docs/realtime.md#exercise-expiry-on-a-disposable-service).
The workspace, demo, Python and installed-client checks passed. Probes still require
an accepted TCP connection.

### Report latency and admission by operation

Compare warm response times for each operation and journey direction
within the same concurrent workload. Verify per-group totals and
permitted retries before checking an optional regression budget.
Exercise a hidden slowdown, a missing group, reassigned counts,
simultaneous calls and a mixed loopback comparison. The Rust suite,
demo, Python checks, installed client and loopback checks passed.
Matched 48,888 [isolated and mixed responses](docs/measurements/matrix-clocks.md#isolate-journeys-from-sampled-matrices).
Small groups can make a percentile depend on a single request.
CPU and memory are process totals.

### Compare the memory and latency of the shared departure index

[Measured `47627fb` against `7af61c2`](docs/measurements/matrix-clocks.md)
across three graphs. The initial eight-client comparison reduced
peak RSS by 3.1–10.1%. With longer runs, p95 for matrices fell on
all three networks. The combined workload on C still cost 1.5%
more CPU and 3.4% more time at p95. Live bytes at idle rose by
0.07–2.37 MiB in a separate allocation profile.

Checked 89,400 HTTP responses across workloads from one to 32
clients. Every reply matched. Larger window and wider walk results
also agreed. At 32 clients on C, mixed p95 rose by 19.6% with retries.
Repeated the 256-round installed-client workload with
disconnections and invalid inputs. After idle, each service had
one thread and one listener. No process memory ceiling is implied.

### Index scheduled departures only where the vehicle order changes

Added a [shared index](crates/kernel/src/transit/raptor/order.rs)
for unpriced searches. Readers on the same service mask share each
sorted column. Keep natural order otherwise, with a full scan for
overtaking runs beyond the 16 MiB budget. A reader can pin columns
from an evicted calendar until its search finishes.

Checked 625 four-trip columns against enumeration, including ties,
negative clocks and the unreachable sentinel. Eight simultaneous
readers built the requested column once. Alternating service masks
and route filters kept the original reader's results. Checked both
search layouts, workspace tests, demo and the loopback server.

### Read scheduled clocks directly from the selected graph

The [scheduled round](crates/kernel/src/transit/raptor/scheduled.rs)
keeps a reference to the boarded trip. Only the fare search still
transposes clocks by stop. The original departure order, inactive
services, ties, overtaking and reboarding rules remain in force.

Compared scheduled and frequency matrices with and without fares,
including 46,872 positions in larger unpriced batches. Workspace
checks, demo and loopback passed. In 32 runs of the [refresh test](tests/support/live.rs),
each matrix kept its initial timetable across all six rows while new
readers saw the cancellation. Calendar and prediction changes still
require their own dated selection.

### Check matrix memory from the allocator through the installed client

[Compared the same three graphs](docs/measurements/matrix-walks.md)
with one, four and eight clients. All 24,000 HTTP responses agreed,
including the longer repeat. In the first series eight-client peak
RSS fell by 8.6% to 25.8%. On C, p95 rose 3.5% and then 2.7% in
the repeat. Wide walks used more CPU on all three graphs.

Checked 46,872 additional positions across different thread counts
and output chunks. Repeated the 256-round Python check with eight
readers per server. All responses and recovery checks passed.

### Allocate walking costs as a matrix reaches streets

Reused the [block directory](crates/kernel/src/street/walk/labels.rs)
for forward access and reverse egress. A test exposed the final growth
past the graph size. Cap it and reset both connector states between
walks. A worker can retain its largest allocation until the batch ends.

Checked forward and reverse trees against separate searches, scheduled
and frequency samples, fare matrices, workspace checks, demo and
loopback. All 1,152 entries from the three mixed workloads agreed
between the previous eight-thread and new single-thread streams,
including 57 unreachable cells.

### Compare socket capacity and response integrity

With [four accepted connections](docs/measurements/concurrent-routing.md#limit-accepted-connections)
each of 16 bursts used five TCP descriptors including the listener.
After release all 1,024 requests completed. Matched 12,870 responses
across 25 operations with up to 64 clients and explicit busy retries.
All 64,800 responses in six paired runs per group agreed. Paired p95
changed by −1.2% to +2.3%. Repeated the [installed reader workload](docs/measurements/python-readers.md#repeat-after-limiting-accepted-connections).
On C, RSS remained 151.50 MiB above startup. Check live allocations
separately before attributing the difference to the pool.

### Bound connections before reading the HTTP request

Reserve socket capacity before accept. Enforce one deadline per full
header and per stalled write. Keep [query admission](docs/http.md#limit-connections)
and the routing deadline separate. The Python pool drops an idle
connection with a pending EOF before it sends another query. CLI help
shows only the available transports and file formats.

Verified the four feature combinations, paused-clock transport tests,
loopback recovery, workspace checks, demo and installed package on
Python 3.11, 3.13 and 3.14. A delayed response may outlive the header
timer. All clients share the connection limit, including health checks.
A full listen queue can delay or refuse a new connection before HTTP.

### Measure a complete read, a cancellation and recovery on the same server

[Exercised the installed client](docs/measurements/python-readers.md)
on three networks with eight reading threads. All 147,456 routes and
1,536 complete matrices agreed with the stream. Checked 1,536 partial
reads, 1,536 expected rejections and a fresh call after idle on each
server. One thread and one listening socket remained after 12 seconds.
RSS stayed 73–99 MiB above startup. A single run cannot rule out a
leak or establish a production memory bound.

### Check all read-only operations in the HTTP workload driver

[Regression tests](scripts/test_compare_http.py) caught seven missing
operations and retries after a truncated refusal. Check the operation
lists against the protocol. Require integer row counts and accept a
[supply band](docs/service.md) without a departure. Replayed all 32
documented requests and an empty band on the synthetic graph fixture
with one, four and eight clients. All 891 replies matched. The 43
script tests, Ruff and strict type checks passed.

### Let Python threads share a resident graph

[Start a child or connect to a loopback service](docs/python.md#share-one-graph-across-threads).
Reserve capacity before encoding, verify the entire terminal response
and return only complete connections to the pool. Closing a partial
read discards one connection. Reject inherited iterators on both
transports. A full pool and an explicit server refusal have separate
sources. The caller decides whether to retry a known refusal.

All 50 installed tests passed on Python 3.11, 3.13 and 3.14. A separate
fork check confirmed that the parent completed both reads and reused
its handles. Ran the examples, real loopback transport, Ruff, strict
type checks, 587 workspace tests, documentation checks and demo. The
service is unauthenticated and requires a trusted local machine.

### Validate Python frames before reusing a stream

[Two installed-client checks](scripts/check_install.py) accepted a
passenger assignment with a matching row count and no final summary.
Check the order, type and count in a [response reader](python/viafold/_wire.py).
Separate the [typed queries](python/viafold/_queries.py) from the
[child process](python/viafold/_client.py). Preserve existing methods
and the distinction between an invalid query and a broken stream.

Ruff, strict type checks, 32 installed tests, three framing tests
and CLI and HTTP comparisons passed with Python 3.13. The local
stream still accepts one query at a time.

### Compare the cost of sharing destination preparation

[Compared `4524d02` with `cf7bba1`](docs/measurements/destination-builds.md).
All 117,600 HTTP and 6,912 native replies matched. The 31 installed
package tests and loopback check passed. At eight simultaneous requests
for the same key on a fixed service, paired CPU time fell by 4.6–16.6%
and peak RSS changed by less than 0.5%. Independent requests saw much
smaller changes. On A the four-client paired p95 rose by 3.4% and
remained 1.7% higher in a longer comparison.

### Correct the attribution of an earlier departure change

[Checked three records for the same deadline](docs/reference-checks.md#separate-a-change-in-viafold-from-an-otp-clock-gap).
The single second in earlier log entries was a shift between Viafold
versions. OTP departed 30 seconds later and arrived 31 seconds earlier.
Two subsequent Viafold builds returned identical answers across 240
requests. The archived OTP clocks still differed on 158 of 211 shared
journeys. Keep the access and exit clocks separate from the transfer.

### Coordinate simultaneous reverse searches for one destination

[Holding the first search open](crates/kernel/src/options/bounds/destinations/tests.rs)
showed two computations for the same key. Allow another caller to
use the finished entry or stop on its own deadline. Share the
[completion signal](crates/kernel/src/completion.rs) with
the service index. Keep eight pending keys per index. Bypass the
directory when the smallest entry would exceed the payload limit.

[Tests](crates/kernel/src/options/bounds/destinations/pending/tests.rs)
cover readers on both formats, unrelated destinations at capacity,
retired owners and unrepresentable values. All 587 workspace tests,
Clippy, documentation checks and the demo passed. Stress, policy and
reference replays matched on three networks. The OTP panel still has median
absolute clock gaps of 32, 69 and 0 seconds. A running reverse search
can finish before the owner's next cancellation check.

### Check repeated destinations across independent and synchronized readers

[Compared `10ad920` and `4524d02`](docs/measurements/destination-bounds.md).
All 114,720 HTTP and 6,912 native replies matched. With eight independent
clients on B, paired CPU time fell by 29.4% and p95 fell by 15.4%.
Median peak RSS rose by 3.7 MiB. On C a 4.6% increase in paired p95
became a 1.8% decrease in the longer repeat. The serial stream's replay
p95 rose on A and B. All 31 installed package tests and the loopback
service passed. Check whether simultaneous misses repeat the reverse
search before the first result enters the store.

### Read shared destination bounds without expanding each hit

[Repeated destinations](crates/kernel/src/options/bounds/destinations.rs)
share the two states of each stop. A time and boarding search can
store both states in six bytes when each value fits exactly. Retain
the wider form for a walking objective or larger boarding counts.
Keep the same limits on egress legs and rows. No graph migration.

The old cache copied two arrays for every reader and could not hold
even one destination on a 22,000-stop fixture. [Tests](crates/kernel/src/options/bounds/destinations/tests.rs)
check the last row that fits, sentinel values, the two states of
every stop and eight independent readers across eviction. All 581
workspace tests, Clippy, documentation checks and the demo passed.
Across three networks, 810 stress cases, 1,440 policy checks and 240
archived comparison cases retained the same Viafold answers. An
[earlier Viafold version](docs/reference-checks.md#separate-a-change-in-viafold-from-an-otp-clock-gap)
had one different departure. Simultaneous misses can still
compute the same rows.

### Check service index sharing under bursts and independent arrivals

[Compared `9fd588a` with `10ad920`](docs/measurements/service-index.md).
All 73,776 HTTP and 6,912 native replies matched. With eight synchronized
clients alternating interpolation rules, paired CPU time fell by 34–56%,
peak RSS by 5–11% and p95 by 16–31%. Independent four-client calls
alternating overnight dates used 8–35% less CPU.

The fixed-service control gave mixed results. With one client the longer
run still showed a higher median p95 on two graphs. First native replies
took longer on all three. Link checks and 31 installed package tests
passed. Verify the cost of unpacking cached destinations separately.

### Share service indexes across simultaneous passenger searches

[Sixteen cold callers](crates/kernel/src/options/search/index_tests.rs)
used different copies of the running vehicles. Coordinate one build
per matching service, interpolation and walking policy. The directory
tracks up to eight keys and 16 MiB of masks. Further unmatched work
runs privately. Keep one resident entry up to 16 MiB. A larger result
can serve callers already waiting for it. A failed builder allows the
remaining readers to retry. Check the original token even when no
alternate transfer table is present.

All 576 workspace tests, Clippy, documentation checks and demo passed.
[Controlled interleavings](crates/kernel/src/options/search/index/cache/tests.rs)
cover cancellation, takeover, unwind, eviction, capacity and rates
finishing after journeys. Compared 810 held-out journeys, 1,440 walking
policy requests and 240 archived comparison cases. Viafold answers
matched the previous build. One historical departure had moved one
second relative to an earlier Viafold version.
Cancellation can still wait for the vehicle graph to finish.

### Measure simultaneous requests for the same service data

[Coordinate the clients](docs/measurements.md#send-one-request-to-all-clients-together)
at every request and release the group after a failed comparison.
Keep rotation as the default. Report the schedule alongside the worker
count. Include both schedules in the HTTP checks.

Python lint, formatting, strict typing and 40 script tests passed.
Verified 40 warm replies on the documented example. Two pairs of runs per group
with one binary at one, four and eight clients agreed on 3,456 serial and
warm replies across four workloads. This checks the driver. Timings
include coordination and cannot predict independent arrivals.

### Compare calendar cache hits and replacements under load

At `9fd588a` [6,000 HTTP responses](docs/measurements/concurrent-routing.md#read-calendars-during-a-replacement)
matched `68d4d70` at one and four clients across three graphs. Keep
one cached window per revision. With one different date and four clients,
warm elapsed time fell on B and rose on A and C. Peak RSS rose on C by
6.3 MiB. Alternating dates can still rebuild a timetable on every request.

Verified 31 installed package tests, loopback and documentation checks.
Compared 810 held-out journeys, 1,440 walking-policy requests and 240
archived comparisons. No Viafold answer changed. The single second
in an earlier comparison measured a change between Viafold builds.

### Let readers use a published calendar during a replacement

Two [interleaving tests](tests/support/calendar.rs) failed against
the original cache. A lookup of the published date waited on another
date's projection. A cancelled replacement could evict the previous
entry. Prepare one replacement outside the lock and check cancellation
while waiting and between trip batches. Pass the original request token
into analytical preparation as well as detailed searches. See
[overnight trips](docs/protocol.md#overnight-trips).

All 571 workspace tests, Clippy, documentation checks and demo passed.
Sixteen simultaneous misses shared one result. Eight readers checked
96 searches across daylight saving and year boundaries. The replacement
can still take time to copy a schedule or validate individual trips.
A pinned reader can keep an evicted timetable alive.

### Compare HTTP waiting and immediate refusal

At `68d4d70`, [four paired trials per setting](docs/measurements/concurrent-routing.md#hold-one-waiting-request-per-worker)
matched 9,216 warm requests and 288 serial replies. With eight workers
and a one-second wait, rejections fell from 2,840 to zero at 16 clients
and from 7,425 to 4,606 at 32 clients across three networks. The p99
fell and the median rose in every group. CPU and peak RSS moved in
both directions. The largest increase in peak RSS was 12.3 MiB.

Documentation and link checks passed. These are closed-loop comparisons
with explicit retries. They do not predict an arrival rate guarantee.

### Bound waiting for local HTTP capacity

Allow [one waiting request per worker](docs/http.md#absorb-a-short-burst)
for up to ten seconds. Acquire a worker before reading the body or
selecting a snapshot. Release the waiting place on admission, timeout
or cancellation. Immediate refusal remains the default. Queue time,
upload and routing have separate limits. This bounds requests waiting
for routing capacity. It does not bound open sockets.

All 566 workspace tests, Clippy, documentation checks and demo passed.
Verified 38 Python script tests, 31 installed wheel tests and live HTTP.
Hold uploads open to test admission, rejection, health and recovery.
The paused clock covers ordering, cancellation and timeout. Compared
10,240 warm replies with up to 64 clients and four workers. Every
completed reply matched the serial result. Retries are explicit.

### Compare bounded and independent routing workers

The [concurrent matrix panel](docs/measurements/concurrent-routing.md)
compares `9dc0d02` with `abc8c6d`. All 21,384 replies matched at one,
four and eight clients. With eight, the median paired CPU reduction
ranged from 5.4 to 27.5% and the peak RSS reduction from 18.2 to 35.3%.
The warm p95 rose on A. The six serial calls on the eight-worker
server took nearly twice as long on B. In a separate 16-client run
the p95 rose on B and p99 rose on A. Keep these costs open.

All 563 workspace tests, Clippy, documentation checks and demo passed.
Verified 38 Python script tests, 31 installed wheel tests and loopback service.
Compared 810 held-out journeys, 1,440 walking-policy requests and 240 reference
cases. No output changed. The previous one-second shift was between
Viafold versions. The routing limit excludes refresh and transport.
The server continues to admit only local trusted clients.

### Leave a share of the routing budget for later arrivals

The first parallel matrix used seven of ten threads, leaving one
for each of three peers. Divide the free extras across the remaining
callers. [Configure the caller count and total together](docs/installation.md#share-routing-threads)
before sharing an engine. The provisional extra-only constructor has
been replaced ahead of release. Only the two counters are locked.

All 126 focused tests, Clippy, the embedded example and loopback checks
passed. Verify the 3, 3, 2, 2 split, surplus from a smaller call and
out-of-order completion. Twelve simultaneous feeds confirmed the
original 64 MiB validation still applies. Across six matched process
pairs per graph and client count all 6,912 warm answers agreed. A
four-worker server can spend longer on a single isolated request.

### Count refused attempts and tail latency in HTTP comparisons

[Separate the load offered by clients from the admitted work](docs/measurements.md#exercise-excess-demand).
Compare up to 64 clients and eight workers. Count only complete
matching replies toward throughput. Include waits for busy responses
in the latency sample. Report p99 and the total attempts alongside
the existing checks. Retry only an explicit busy response, with a
finite opt-in limit. Add the 16-client example to CI.

All 38 Python script tests, formatting and strict type checks passed.
On `f7d92f5` the loopback example verified 80 completions. Four
self-comparison pairs at each of 4, 16 and 64 clients with four
workers verified 7,680 warm requests and recorded 2,819 additional
refused attempts. The small fixture checks correctness and the
accounting of retries. Its throughput does not predict production
capacity.

### Close a rejected HTTP upload explicitly

A load run reused a connection after an admission refusal and failed
with a broken pipe. The server had skipped the request body without
declaring the connection closed. [Signal closure](docs/http.md#handle-failures)
on these paths. A client can reconnect after a confirmed busy response.

The header regression failed before the fix. All ten binary tests,
Clippy and the [real socket check](scripts/check_http.py) passed.
The latter withholds the upload until the server confirms admission.
Replayed the synthetic mixed workload with 64 clients and eight
workers. All 320 warm replies matched the serial reference with
bounded retries of explicit refusals. Other transport failures
remain errors.

### Bound concurrent HTTP routing and stalled writes

Add [a shared thread limit](docs/http.md#capacity-and-privacy)
and keep the JSON decoder off the event loop. The producer owns one
slot until it stops writing. Preserve 400 for malformed requests and
503 for expired snapshots. A 50 ms deadline used to leave a full queue
blocked for over two seconds in the [regression test](tests/support/http_output.rs).
Use the remaining deadline for backpressure and keep cancellation
records deliverable when the queue has room.

All ten binary tests passed, including health, release of eight
simultaneously stalled readers and rejection of partial output.
The [loopback test](scripts/check_http.py) held both slots with
incomplete uploads, verified overload and recovered on the first
completion. The release service, CLI, embedded build, Clippy and
Python checks passed. The service remains for trusted local programs.
The routing limit does not bound open sockets or total memory.

### Limit parallel work across Rust queries

[Share extra workers](docs/installation.md#share-routing-threads) by
reserving them once per prepared query. Keep the requested maximum
for memory validation. Apply the same budget to analytical and detailed
matrices, facility selection and derived realtime views. Use one
initialization path for street and transit graphs.

All 112 targeted tests passed. [Eight simultaneous readers](tests/support/parallelism.rs)
on two snapshots reserved five spare workers between them. Sixteen
concurrent readers reproduced serial and differently chunked matrix
output over four passes. Cancellation, sink failure and unwind returned
the reservation. Clippy and the embedded Rust example passed. Callers
still have to bound admission and raw kernel use.

### Use the calling thread for a parallel batch

The four-job test in [the platform helper](crates/kernel/src/sys.rs)
found that the caller did no work. Run the first job on that thread.
The test now sees one caller and three additional workers. Check input
order, empty and single-job batches and unwinding from each position.
All 194 kernel tests, seven kernel examples and Clippy passed. This
change does not limit concurrent callers.

### Check the fare change against individual journeys

Repeat the [priced and unpriced controls](docs/measurements/paired-itineraries.md#advance-a-sampled-frequency-clock)
on three graphs. The measured kernel sources match `7e6907f`.
Individual journey replies matched the earlier version. Warm p95
rose 0.249 ms on B. Leave the first batch on A and the tail on B
open for further work. Checked local links and diagrams.

### Skip missed headway departures in the fare matrix

The [first comparison](docs/measurements/paired-itineraries.md)
exposed higher CPU cost on the frequency workload. Specialize the fare
update for each source and advance to the first possible departure
arithmetically. Preserve the sampled offset and the inclusive period end.
[Boundary tests](crates/kernel/src/transit/mcraptor/tests.rs) compare
individual vehicles on short periods and cover long and overnight clocks.

The full workspace passed 550 tests, Clippy, documentation checks and the
demo. The native fare comparison passed on scheduled and frequency fixtures.
In five more process pairs per configuration all 38,880 matrix values
matched including nulls. On B with four workers, priced CPU fell from
2.231 to 1.397 s and peak RSS from 297.8 to 290.3 MiB. The paired journey
migration still increases first-batch cost on A.

### Validate frequency templates in both matrix searches

[An active template without stop clocks](crates/kernel/src/transit/raptor/preparation.rs)
passed fare preparation. Check selected trips before constructing the
frequency or scheduled layout. The selected case now fails cleanly and
the excluded case succeeds, including an empty destination list.
The RAPTOR, linked, native and reference tests passed. The change
preserves the independent draw order and the check on all headways.

### Retire the duplicate Rust itinerary API

Remove both entry points, the extra parameter and warning types,
the scheduled planner, fallback and turn order simulation. Read the
passenger path once in [leg reconstruction](crates/kernel/src/itinerary/options/reconstruct.rs).
Drop itinerary state from the fare matrix. Preserve the boarding
charge on linked trips without storing a chain of parent states.
[Eight readers](tests/linked.rs) share a reloaded graph, alternate
a price cap and cancel independent queries. The graph bytes remain
unchanged.

The workspace passed 547 tests, Clippy, documentation checks and the
demo. Compared 1,440 passenger rows on three graphs with one and four
workers. Seven [tied results](docs/accuracy.md#migrate-paired-itinerary-callers)
differ from the retired search. The 810 held-out queries, 1,440 walking
policy cases and 240 earlier comparison cases retained the high-level
engine's responses. This preserves existing reference disagreements.

### Move paired itinerary callers to the passenger search

Migrate the preparation, endpoint, service and export tests. Add a
[paired example](examples/paired_itineraries.rs) and [migration guide](docs/advanced.md#choose-the-rust-itinerary-search).
Compared both searches on 480 fixture pairs and checked exported rows
with and without geometry. The [external comparison](docs/accuracy.md#migrate-paired-itinerary-callers)
found seven tied rows with different ordering or legs. Checked the
example, Clippy, service and export suites, endpoint reuse and turn
restrictions in both directions with eight simultaneous readers.
The inventory cannot identify downstream callers outside this tree.

### Validate selected trips in the passenger service index

The [preparation regression](crates/kernel/src/transit/raptor/preparation.rs)
returned a successful empty batch after a selected trip lost its stop
times. Share the arrival and departure count check with matrix preparation.
Validate during construction of the service index. Keep excluded
patterns out. Never publish a partial index. Verify selection, empty
batches, frequency templates and that neither matrix timetable is built
for paired options. Service, native and reference tests passed.

### Enforce the stop margin before breaking walking ties

A [longer walk to an earlier feeder](tests/service/alternatives.rs)
exposed an extra route when the walking preference was enabled.
Apply the [margin](docs/advanced.md#retain-nearby-scheduled-departures)
before considering a shorter walk. The 59, 60 and 61 second cases
and the native and service suites passed. Reproduced 54 GTFS files.
With the preference enabled all 120 pairs on the scheduled graph
matched the previous option counts and clock pairs. The representative
itineraries within a tie can still change.

### Preserve tied routes through common onward vehicles

Two [synthetic cases](tests/service/alternatives.rs) reproduced a
lost feeder and an incorrectly excluded arrival at the door. Compare
histories through predecessor links and [bound the additional work](docs/advanced.md#retain-nearby-scheduled-departures).
Use exact stop and destination margins without changing default
Pareto ranking. Exhaustion fails the call.

Reproduced 53 GTFS fixtures. Clippy, service, native and reference
tests passed. The one- and four-worker comparison recovered all 124
zero-margin and 166 one-minute alternatives on the scheduled graph.
Duration ties can still change option order or the choice of platform.

### Rank route alternatives before reconstructing legs

Two [small cases](tests/service/itineraries.rs) exposed opposite
losses. Transit could hide the direct choice and a faster walk could
hide every transit choice. [Group by route](docs/advanced.md#group-trips-by-route)
and allow an independent street comparison in the same pair search.
Keep detailed stop grouping by default. Share output conversion and
avoid a temporary vector per itinerary.

Service tests, exports, journey windows and Clippy passed. Over 1,440
paired calls with one and four workers, all fare results agreed with
the previous API. Ten unpriced comparisons still lack tied alternatives.
On two fastest-only ties, the optional walking preference saved 32 and
55 seconds of walking with unchanged arrivals and boardings.

### Share departure samples with paired trip options

An ordinary scheduled fare search selected 28,539 seconds on the
synthetic network. The minute grid started at 28,500. Add
[origin-seeded clocks](docs/advanced.md#choose-departure-samples)
to reproduce the former departure and all legs. Keep the fixed grid
by default. Reject draws on explicit clocks and arrival deadlines.
Reuse one buffer per draw sequence and keep headway offsets separate.

The service, native, independent reference and Clippy checks passed.
[Eight readers](tests/service/sampling.rs) shared a reloaded graph with
two seeds. All 56 successful queries matched independent searches,
and eight separate tokens cancelled only their own calls. The window
of exactly 200 minutes is still unsupported for this sampler.

### Spend less CPU verifying unchanged sources

Update the [SHA-2 dependency and notices](THIRD_PARTY.md) and share
lowercase digest formatting with realtime revisions. Check the digest
of a known [realtime fixture](tests/realtime.rs) independently.
The [alternating hit comparison](docs/measurements.md#check-unchanged-sources)
used 64–68% less CPU on one arm64 machine. Existing managed graphs
remained valid. A separate refresh trial still peaked 65.5 MiB above
a plain build. Workspace checks, demo, package installation, loopback,
the cache examples and both build comparisons passed.

### Use managed imports from the CLI and Python

Expose [`build --reuse`](docs/installation.md#reuse-a-saved-graph-after-checking-its-inputs)
and [`build_cached`](docs/python.md#reuse-the-import-between-runs). Keep
the default create-only mode. Report status separately from warnings.
[Check the full graph](scripts/compare_builds.py) in CI after creation,
reuse and rebuilding. A separate process test requires one publisher.

The [release comparison](docs/measurements.md#verify-the-import-cache)
preserved plain file bytes and all 360 journey replies. Two interrupted
writes left the old graph available. A hit still has to read all inputs
and a refresh reached 38.3 MiB more than a plain build in the first
comparison. Workspace lints, publication and import tests, Python checks,
the installed client and loopback service passed.

### Verify the full import before reusing a saved graph

Add [explicit graph reuse](docs/installation.md#reuse-a-saved-graph-after-checking-its-inputs)
in Rust. Bind the input bytes and order, all build options and format
to a managed graph. A test first reproduced an inherited base identity
on a changed timetable. Drop only the reserved note on updates,
calendar projections and scenarios. Keep ordinary saving unchanged.

[Tests](tests/build_cache.rs) match the observed import with independent
byte builds. [Cache checks](tests/build_cache/reuse.rs) cover same-size
replacements with identical timestamps, multiple feeds, six callers,
damaged graphs and failed refreshes. The workspace lints and import,
scenario, update and stream checks passed. This requires stable trusted
inputs and cooperating writers on a local filesystem.

### Reduce initial boarding work and share the service index

[Restrict the final boarding round](docs/measurements.md#limit-the-initial-boarding-choices)
to the union of accessible pickups. Group dense choices by stop and
defer the reverse journey graph until a clock search requests it.
[Tests](crates/kernel/src/options/search/index_tests.rs) cover both
orders of use, changes in allowed patterns and walking policies.

Across three networks, 288 individual assignments and 5,760 HTTP replies
agreed with their controls. Process CPU fell by 14–44%. Four-client
peak RSS on the smallest network rose by 1 MiB in the reverse run.
Ordinary route replies matched on 240 archived comparisons, 810
additional requests and 1,440 policy checks. Replay p95 rose up to
0.075 ms in the native control. The local check passed 519 tests and the demo ran.

### Stream frequency-weighted line and stop loads

Expose [frequency assignment](docs/frequency-assignment.md#run-the-assignment)
in Rust, Python, the CLI and HTTP. Share demand validation, graph
preparation, interval accounting, row limits and cancellation with
timetable assignment. Include the service band when projecting adjacent
dates. Reject trip detail and vehicle capacity on pooled demand.

The [tests](tests/assignment/frequency.rs) cover half-open bands,
in-seat changes, independent feeds, rejected snaps, one-record batches,
failed sinks and cancellation. The Rust example reproduced the split
of 4 and 8 riders. The installed package passed 29 tests. The loopback
service and CLI agreed on all rows, including the terminal count.
The comparison tool now requires a final assignment summary.

### Choose the first suitable service for weighted demand

Add the [stationary kernel](docs/frequency-assignment.md). Count
scheduled, exact and headway starts in each band. Share one strategy
per destination, allow directed changes and follow dated through
trips. The third network exposed an unsupported in-seat connection.
Keep two [regressions](tests/frequency_assignment.rs) for through
services, including a branch missed by one second.

The choice tests enumerate every nonempty subset of up to eight
alternatives. Across three graphs, 288 pairs with four policies agreed
with individual calls and reversed input. All 472 groups retained
their weights and travel time within relative tolerance 1e-10 with
a unit absolute scale floor. Fixture regeneration, Clippy and the
native tests passed. These are estimates under stationary rates.
Capacity constraints and timed connections require separate analysis.

### Charge exact street ends consistently in timed walks

Two deterministic tests reproduced a [partial-edge clock error](docs/measurements.md#time-a-walk-at-an-exact-endpoint).
At a terminal vertex, count the full edge from its start and zero
from its end. Check a real off-street connector, an earlier visit
to the same coordinates, limits, both search directions and the
original whole-second clock. Preserve the stored projection.

The 1,066 source-node queries kept their coverage and geometry.
Eight elapsed times moved by a second. Of 240 reference replies,
one boarding moved to a later stop of the same vehicle and one
departure gap grew by a second. All 109 deadline replays and 389
ride checks passed. The workspace passed 496 tests, Python checks,
fixture regeneration, documentation examples, the demonstration and
430 independent deadline replays. Four-client p95 changed in both
directions on repeated runs. No registry upload.

### Preserve attached one-way walking paths during island removal

Reproduce the loss on chains around the [component limit](crates/kernel/src/street/build/tests.rs)
and a [one-way station branch](tests/streets/landings.rs). Check
connectedness on foot across either orientation while keeping
each permission directed. Compare both clock directions, full search
and hierarchy, rebuilt fixtures, stations and round trips.

[Audit three rebuilt graphs](docs/measurements.md#retain-a-connected-one-way-approach).
All 377 walks at original way endpoints remain available in the
permitted direction. Sixteen returns became unreachable. One bicycle
ring no longer has a path back to the network. Of two longer walks in
the permitted direction, one exposes 10 mm of spurious partial street
time. Check the exact vertex separately. Build peak RSS changed by
−2.76 to +0.49 MiB in four alternating pairs per graph.

### Link the endpoints of one-way footpaths

The [one-way maps](tests/streets/landings.rs) lost both landings under
the two-way projection rule. Retain the graph vertices as candidates,
orient their zero-length legs and require a search between distinct
landings. Check indexed projection against an exhaustive scan, off-street
costs, stop links, departures and deadlines, transfer margins, sampled
and journey matrices, hierarchy and reload.

On [three networks](docs/measurements.md#project-to-a-one-way-landing)
52 of 71 lost walks returned. Separate original end nodes from stop
splits. All 17 remaining losses at source endpoints involved street
pruning. The fixed-graph checks matched. Peak RSS stayed within
0.2 MiB in six CLI groups, with some small latency increases.

### Respect pedestrian restrictions and conveyor directions

Reproduce unauthorized reverse walks on a [synthetic grid](tests/streets/directions.rs).
Intersect OSM moving walkway, escalator and directional foot rules
with the existing permissions. Test direct searches, hierarchy and
plain matrices, station access, transfers, adjacent seconds, reload
and all three profiles. Rebuild to use the new directions.

[Check 24 builds](docs/measurements.md#enforce-pedestrian-direction-at-import)
and 533 directional ways against independent OSM reads. No reverse
access remained where forbidden. Three arrivals changed on 360 general
requests. The permission change alone cost 71 permitted walks at a
one-metre snap limit. Preserve these cases for the endpoint check.
Run the full suite, demo, Python checks, station example and fixture
reproduction. Keep the existing clock for street escalators.

### Separate tunnel links from walking through an underpass

[Trace a platform change](docs/accuracy.md#separate-the-projection-from-the-transfer)
from the projected position to the actual connector, walk and next
vehicle. Compare four builds on 192 requests each. A tunnel link made
a 164-second change take 200 seconds. The 233-second OTP walk used
an escalator. Changing its speed alone saved 16 seconds. Neither
diagnostic justifies a new default.

[Exercise a one-way exit and entry](docs/stations.md#cross-a-street-between-platforms)
over three maps with identical geometry. Check direct walks in both
directions, a platform lookup, transfer margins, adjacent departure
and deadline seconds, and reload. Reproduce the GTFS and OSM fixtures.
Run the full suite, demo and Python checks. Escalator direction and
elapsed time still need independent checks on the street layer.

### Trace station entrances before and after island removal

The [default OTP rebuild](docs/reference-checks.md#check-the-order-of-entrance-linking)
reproduced 192 journey clock pairs or missing results. In a separate
diagnostic build relinking 13 isolated doors brought five large
entrance gaps below 11 seconds. The four large address gaps remain.
[Trace the sixth entrance gap](docs/accuracy.md#account-for-the-connected-walk)
to a walking preference. Account for the residual 10,851 ms with
stair, turn, distance, connector and rounding costs.

[Check 39 and 40 vertices](tests/stations/streets.rs) before and after
a profile excludes stairs. Compare both clock directions with the
original grid at adjacent seconds and after graph reload. Reproduce
the fixture, check Python and run the full suite and demo. The routing
policy is unchanged. Street projections still require local verification.

### Walk along eligible pedestrian multipolygon boundaries

[Opt in](docs/installation.md#walk-around-an-outdoor-pedestrian-area)
from Rust, Python or the CLI. Keep direction and access checks on
the relation, ways and nodes. Join complete outer rings before island
removal. Preserve independent street rules and avoid drawing chords.
The [fixture](tests/areas.rs) failed without perimeter import. Check
partial rings, barriers, later records, two feeds, disconnected ways,
reload, profiles and direct and transit limits at adjacent seconds.

[Compare 27 builds](docs/measurements.md#build-with-pedestrian-boundaries)
with `0a997f8`. Default graph bytes matched on three extracts. Check
633 new ways against OSM and follow every stop split. Enabling the
option cost 8–14% more build CPU. Reachability matched on 360 requests
with estimates allowed. Five clocks changed, one by 135 seconds.
[Trace the conflicting lifecycle tag](docs/accuracy.md#test-a-pedestrian-perimeter)
behind two discrepancies with OpenTripPlanner. Keep it excluded.
The 96-address panel remained unchanged. Run the full suite, demo,
fixture comparison, Python checks, installed package and loopback.

### Count the minimum boardings in stop order

[Scan each newly reachable prefix](crates/kernel/src/options/bounds/boardings.rs)
once and follow through links within the same boarding. Compare both
states at every stop in 768 two-feed cases with the original Dijkstra
criterion. Release the duration scratch before counting rides.

[Compare with `fb98b22`](docs/measurements.md#count-boardings-by-stop).
Native journey CPU fell 4–10% and p95 fell on three networks. The
first request can take longer. The combined comparison with `f142f44`
lowered mixed-speed CPU but fixed-speed p95 still rose in some groups.
Verify both array lengths directly and correct three link counts
that previously included the reverse table descriptor in the stop
count. The payload totals are unchanged.

Run the full suite (475 Rust tests), demo, loopback and native journey
comparisons. Match 23,040 HTTP and 7,200 CLI responses, 1,440 policy
checks, 240 passenger requests and 810 held-out cases with 430 latest
departure checks.

### Reuse incoming distances within an exact interval

A [three-distance check](crates/kernel/src/options/bounds/transfers.rs)
reproduced the duplicate allocation at a new speed. Cache the admitted
links in millimetres. Reject reuse at the first excluded distance, with
a different source or after a station row falls back to exact pricing.
Recheck all incoming costs, lower bounds and latest departures against
fresh indexes. The graph format and passenger policy are unchanged.

[Compare with `f142f44`](docs/measurements.md#share-distance-arrays).
At mixed speeds four clients used 0.6–4.1 MiB less at peak. Fixed-speed
p95 rose by up to 1.88 ms with four clients and native CPU rose by up
to 2%. Check the full suite (474 Rust tests), demo, loopback and native
journey comparisons. Match 11,520 HTTP responses, 2,400 paired CLI
responses, 1,440 policy checks, 240 passenger requests and 810 held-out
cases including 430 latest departure checks.

### Keep recent station transfer rows within a shared allowance

The [reproduction](crates/kernel/src/transit/speed/tests.rs) found
all eleven slots empty on switching back after computing one. Retain
up to four previous rates in 512 KiB. Check the exact cutoff, late
growth and completion, pinned views, fractional clocks, cancellation,
reloads and eight readers sharing one workspace.

[Compare with `87f9a59`](docs/measurements.md#retain-recent-station-clocks).
Rows computed on the mixed station replay fell from 4,860 to 1,309.
Four-client p95 fell from 347 to 10 ms and peak RSS rose by 7.7 MiB.
The increase in fixed-speed CPU on B did not repeat with executable
order reversed. Correct the previous breakdown of transfer bytes by
measuring the arrays directly. The index totals remain unchanged.

All 18,240 HTTP answers and 1,440 policy checks matched. Run the
full suite (472 Rust tests), demo, loopback, three native comparisons,
the 240-request passenger panel and 2,400 new and repeated replies.

### Pack incoming walks without spare slots

A [three-feed test](crates/kernel/src/options/bounds/transfers.rs)
reproduced the excess capacity. Check the complete transpose against a
separate traversal with masked patterns, empty rows, duplicate edges
and limits one millimetre apart. Fill in reverse order to keep ties.

[Compare with `757f7ec`](docs/measurements.md#pack-incoming-transfer-rows).
The active index used 17–21% fewer bytes. All 11,520 HTTP responses
matched. At alternating speeds CPU and peak RSS fell on all three
networks. With four clients p95 rose by 67 ms on C. At fixed speed
CPU rose by up to 4.2%. Run the full suite (465 Rust tests), demo,
loopback, three native comparisons and the 240-request passenger panel.

### Reuse active vehicles when the walking policy changes

Separate [vehicle and walk dependencies](crates/kernel/src/options/search/index.rs)
in the passenger index. Keep one bounded entry and pin immutable
references while repricing outside the lock. Compare every incoming
row, stop bound and reverse hint with new indexes after speed, clock
and distance changes. Replace the service index on selection changes.

[Measure 11,520 HTTP responses](docs/measurements.md#change-walking-policy-without-reindexing-vehicles)
against `a582c6b`. All matched. Mixed speeds used 16–63% less CPU.
At fixed speed B with four clients used 4.3% more CPU and p95 rose
by 0.99 ms. Run the full suite (464 Rust tests), demo, loopback,
three native comparisons and the 240-request passenger panel.

### Reuse coordinate buffers when prefix sharing saves no space

Two [street column tests](crates/kernel/src/street/columns/tests.rs)
reproduced the extra allocation on load and on a fresh build. Keep
the original build array or expand only missing high pairs from the
back of the existing column. Test both sides of the break-even point,
block boundaries, signed values, independent edits and re-encoding.

[Compare cold loads and HTTP](docs/measurements.md#reload-geometry-with-little-prefix-sharing)
against `cb5cb98`. Loading the spaced grid used 15.5 MiB less at peak.
The three transit inputs stayed within 0.2 MiB on the inventory check.
Four networks round-tripped exactly from files and bytes, all 17,280
HTTP responses matched and the builder reproduced the same grid.
Four-client p95 increased on all three transit networks. The increase
was smaller on repeating A and B. Run the full suite (463 Rust tests),
demo, loopback, three native comparisons and the 240-request panel.

### Share the passenger service index across Rust entry points

Reuse the graph-owned walk and timetable stores in the constrained
itinerary adapter. A [regression test](crates/kernel/src/itinerary/options/endpoints/cache/tests.rs)
pins both walks while changing the fare cap and last departure.
Keep the existing budgets, graph lifetime and scenario exclusions.

The [adapter replay](docs/measurements.md#reuse-the-passenger-index-between-calls)
matched every itinerary on fresh loads with one and four workers.
Warm batches took 6–18% less wall time but the first batch took
longer. Peak RSS rose by up to 2.4 MiB. CPU fell on C and rose on B.
Run all 461 Rust tests, documentation checks, demo, loopback, three
native journey comparisons and the 240-request passenger panel.

### Avoid unused range tables for scheduled alternatives

Check the selected timetable once. Allocate a range table only for
fastest unpriced itineraries on plain schedules. Test an invalid
timetable even with no origin pairs. All 720 results in the
[adapter comparison](docs/measurements.md#prepare-scheduled-itineraries)
matched `fd45307`. On A the priced batch used 8% less CPU.
Compared with the earlier `cc90061` the passenger correction on C
cost 14% more CPU without prices and 83% more with prices. Retest
index reuse before recommending it for repeat queries.
Run the full checks (460 Rust tests), demo and three native comparisons.

### Enforce passenger transfer rules in the Rust itinerary API

- Reproduced prohibited boardings, a missed minimum, a later legal
  feeder and a collision between feed-local route names in the
  [pair API](tests/service/itineraries.rs). Isolated the scheduled
  adapters. Use the passenger search for mandatory changes, preserve
  scheduled leg clocks and report the graph policy in the notes.
- [Audited 720 results](docs/accuracy.md#replay-each-change) with and
  without prices against `cc90061`. Two changes on C fell short by
  27 and 60 seconds. One now takes a later trip and one is unreachable.
  Rechecked the same pairs with the rule lookup disabled in isolation.
  The scheduled sampler and passenger search use different departure
  seconds. Positive `suboptimal_minutes` requires a plain unpriced
  schedule and alternatives. Sampled matrices retain their contract.
- Ran the workspace checks (458 tests), demo, three native route
  comparisons and the 240-request passenger panel. One and four workers
  agreed in the Rust adapter. This comparison covers two-minute windows
  and a flat fare. It does not establish parity for arbitrary tariffs.

### Exercise fare matrices in the native comparison

Add an optional per-boarding fare, cap, window and percentile set
to the [matrix example](examples/compare_kernels.rs). Verify the
percentile order before comparing every value. Keep the existing
input defaults and add the [fare workload](examples/fare-matrices.json)
to the current verification job.

Run three process pairs per fixture. Each fare run matched 300
entries, including 116 reachable values on scheduled service and
124 on frequency service. The original 250-entry workload also
matched on both graphs. Check 14 invalid cases, formatting and Clippy.

### Prepare only the timetable used by a matrix

A two-origin test with three fare caps used to construct an unused
trip-major table and seven draw plans. Build [one timetable](crates/kernel/src/transit/matrix/timetable.rs)
and one shared plan. Keep generator state and offsets private.
Preserve whole-feed headway and active schedule validation. A
scheduled graph needs no frequency slots but still needs all fare
draws in its stop buffer.

[Compare three networks](docs/measurements.md#prepare-a-fare-matrix)
with separate calls. All 972 fare entries matched, including 469
nulls. With one or four workers the peak fell by 2.0–14.1 MiB.
Warm times rose in four groups. Check all 449 Rust tests, demo,
seeded chunk and calendar replay, cancellation, reference matrices
and the native comparison on scheduled and frequency fixtures.

### Separate server concurrency from binary order

An identical executable on both sides of the [HTTP comparison](scripts/compare_http.py)
showed a repeatable CPU gap. Reproduce the effect with a [synthetic
change of throughput](scripts/test_compare_http.py), then group
repetitions by client count. Record the order in each report.

[Repeat six pairs](docs/measurements.md#hold-http-concurrency-fixed-within-a-group)
on three networks with 8,640 matching responses. In the B self-check
the median paired CPU difference fell below 1% at both client counts.
The relative p95 improvement held when switching binaries. Keep
the original measurements and small p50 increases visible.
Verify 33 Python tests, lint, formatting, types and documentation.

### Finish transfer searches after all possible stops settle

Collect [stop costs](crates/kernel/src/transit/walk/transfers.rs)
while settling station walks. Count distinct vertices in the cheaper
search, including duplicates only once and retaining stations that
affect ties. Charge the larger directory to the same budget. Test
ties, cycles, an overestimate, a missing count and the integer queue
against a binary heap.

[Check 546,495 ordered rows](docs/measurements.md#price-each-transfer-once)
and the combined change against the previous release build. All 7,200
mixed-policy and 4,320 HTTP replies matched. CPU fell by 3–17% across
the six serial panels. New points on C still cost 0.42 ms more at p95.
An [HTTP self-comparison](docs/measurements.md#control-for-http-run-order)
also reported a slowdown on B. Repeat with independent run orders.
Run all 445 Rust tests, the demo, loopback, 1,440 additional policy
checks, 240 reference cases and 810 held-out journeys.

### Reject exits beyond the boarding budget

Keep the first [reverse round](crates/kernel/src/options/search/reverse.rs)
at each alighting stop. Later rounds can improve a clock without
increasing the minimum number of boardings. Check a final walk
against a later two-ride connection and compare all replayed steps
with and without static bounds. Charge the extra byte per stop
against the worker's existing row budget.

[Six panels](docs/measurements.md#count-remaining-boardings) produced
9–32% fewer forward labels. CPU fell on all six, with higher p95
on C. Trace the shift in cold transfer costs and retain the second
measurement. Check the workspace, demo, 7,200 paired replies, 1,440
policy checks, 240 reference cases and 810 held-out journeys including
430 latest departures.

### Narrow the boarding window on busy patterns

Store two outward-rounded buckets per [period block](crates/kernel/src/options/search/periods.rs).
Keep exact boarding and overtaking tests. Subtract the cost of the
remaining trip from the arrival limit without charging boarding twice.
A failing prototype dropped a one-second exit walk at the exact
door-to-door limit. [Test that boundary](crates/kernel/src/options/search/periods/tests.rs),
clipping, mixed clocks and forward replay around the latest departure.

On the [six-feed comparison](docs/measurements.md#limit-the-last-useful-boarding)
the index saved 10,172 bytes. The combined change used 18–20% less
CPU with little change on the two scheduled networks. The p95 rose
by 0.17 ms on C with new points. Reverse visits did not change.
All 2,400 index-only and 7,200 combined replies matched, as did
1,440 policy checks and 810 held-out journeys. Verify 430 latest
departures and 240 reference cases. Workspace checks and demo passed.

### Reuse verified street transfers across journey requests

The test graph kept both endpoints but lost the 30-second change
after each pair. A [shared FIFO](crates/kernel/src/itinerary/options/endpoints/cache.rs)
now retains successful directed walks and station steps within the
existing 2 MiB limit. Keep the street policy in the key and apply
each query's timetable constraints separately. Test the one-second
miss, full-speed precision, invalidation, mixed eviction, live readers,
scenarios, OSM link reports, cancellation and two station layouts.

[Repeated journeys](docs/measurements.md#reuse-directed-transfers)
needed 60–78% fewer street transfer searches. A and C used less CPU
on the stream. B used 1–2% more in a second comparison. Four-client
latency rose on A and B. All 10,800 main responses, 1,440 policy
variations, 5,040 additional B replies and 4,320 HTTP replies matched.
Check the native panel, 240 reference cases, 810 held-out journeys
and 360 window samples. The workspace, demo and loopback tests passed.

### Retain the complete walk extent with each platform trace

Replace the list of off-path vertices with the [original street extent](crates/kernel/src/street/p2p/area.rs).
Before the change an empty set of platform paths on the test grid
could exceed the new 20-byte budget. Verify the exact size, every
retained predecessor, 121 direct-walk decisions and the previous,
last and following second of a walk away from the platforms.

[Five paired runs](docs/measurements.md#replay-a-walking-extent)
verified 10,800 responses across three networks. The same 24 repeated
endpoint walks took 49–59% fewer payload bytes. Peak process memory
fell by less than 1 MiB on those panels. Some p95 values increased.
Check the native control, 1,440 additional policy cases, 240 reference
cases, 810 held-out journeys and 360 individual window samples. The
workspace, demo and loopback service passed. A change of walking
speed can still trigger expensive transfer preparation.

### Share timed pedestrian work at each junction

Group [directed labels](crates/kernel/src/street/p2p/timed.rs) by
junction for walks to and from stops with turn costs or fractional
station times. Keep the best millisecond arrival on each edge. Preserve
queue ties, both partial seeds and back pointers. Compare complete
state sequences and drawings with the general edge search. Transfers
with a distance limit still use competing time and distance labels.

In [paired releases](docs/measurements.md#time-limited-pedestrian-access)
the new locations used 6–28% less CPU with lower p95 on three networks.
The repeated panels had two small p95 increases. Check all 7,200 timed
and 1,440 additional policy replies, 240 reference cases, another 810
requests with 430 deadline checks and 360 independent window samples.
All 434 Rust checks, the demo and loopback service passed.
The shared performance target remains open.

### Check concurrent answers and resource regressions

Add a [paired loopback comparison](docs/measurements.md#detect-performance-regressions)
with optional CPU, memory and latency limits. Reverse the execution
order and require identical responses across all processes. Exercise
the driver on a reproducible street grid in CI. A fixed timing
threshold on shared workers would be unreliable.

The [concurrent comparison](docs/measurements.md#concurrent-requests-across-networks)
verified 16,800 replies across the storage change and another 9,600
at one and four clients on `5473757`. All three transit graphs kept
the memory savings. Rebuilding plain geometry after an unsuccessful
compression attempt raised the generated grid's peak by 14 MiB.
Throughput and p95 both rose with concurrency. Verified the workspace,
demo, Python checks, grid reproduction and local HTTP driver.

### Compare journeys across sampled departure times and deadlines

[Journey windows](docs/protocol.md#sample-a-journey-window) keep the
winner at each sampled clock. Replay only the ranked representatives.
A loop can use distinct boarding positions. Several expected waits
on one template need not identify separate runs. Share endpoint paths
for a single pair without using a partial path's bounding box to
exclude a direct walk.

[Compared](docs/measurements.md#compare-journey-windows) 1,440 samples
with individual trips and replayed all 278 choices, including 134
next-second deadline checks. CPU fell 14–28% for the five-clock ranges
with fewer complete itineraries serialized. Peak RSS increased slightly
in four groups. Ordinary route p95 increased 0.09 ms on C. Verified
1,512 matrix cells, 810 additional routes, 240 reference replies,
the workspace, demo, Python checks, installed package, documentation
examples and loopback. Nothing is inferred between samples.

### Prefer shorter walks at equal arrival and boarding count

Retain walking choices until a transfer or boarding can no longer
make them win. The [loop example](examples/walk-ties.ndjson)
previously kept a 1,426 s walk in both modes. The [opt-in
policy](docs/protocol.md#prefer-less-walking) now chooses 2 s
on foot and reports the extra waiting. Keep direct walks ahead
of a single ride at equal arrival. Multi-option plans retain
their previous objectives.

[Measure frequency service and three networks](docs/measurements.md#measure-walking-ties).
The extra label comparisons can cost CPU. Warm p95 rose 9.1% on B
with the option. Of 267 common journeys with estimates enabled,
30 saved walking time, 28 added waiting and one changed estimate
status. Both policies kept boarding counts and both clocks, also
in strict mode. Matched 45 choices with a full frontier and checked
195 deadline boundaries. Verified workspace, examples, loopback,
Python checks and the installed package.

### Bound scheduled scans by usable exits

[Compare two departure indexes](docs/measurements.md#compare-scheduled-scans-for-a-deadline)
with the existing pattern scan. Keep the timetable once. Ignore
vehicles wholly outside the usable interval on a reverse probe.
Preserve forward verification. A [connection test](tests/journey_matrix.rs)
shows why the last onward vehicle can lose ten minutes. The
[exhaustive test](crates/kernel/src/options/search/reverse/tests.rs)
previously observed a boarding at second 3 before a window starting
at 7. That intermediate value had no effect on a returned journey.

Passed workspace checks, demo and loopback. Matched 288 individual
requests, 240 reference replies and 810 further requests including
430 latest-departure checks. The measured inner loop improved most
on B. End-to-end gains were small and p95 on C varied across runs.

### Share repeated matrix inputs without changing output order

[Each matrix batch](src/journey_matrix.rs) searches distinct projected
pairs and service windows. Check the original dimensions first. Keep
different coordinates separate even when they project to the same edge.
An internal test previously saw four windows where only two were needed.

Compared with `b8b792d` on [three graphs](docs/measurements.md#share-identical-journey-inputs).
With repeats, CPU fell 27–56% for full rows. Without repeats, elapsed
time rose by less than 1%. A separate control kept the walking grid
and disabled sharing of timetable scans. All 4,224 comparison cells
matched independent trips. The gain from existing timetable sharing
is separate from this change. Passed workspace checks, demo, loopback
and [duplicate entrance and budget tests](tests/journey_matrix.rs).

### Return elapsed seconds under the detailed journey policy

Added [duration rows](docs/protocol.md#duration-only) to Rust, Python,
the stream, HTTP and [file exports](docs/export.md#journey-times). Both
matrix forms reuse one output row. Facility studies keep seconds and
estimate status without retaining extra journey fields.

[Six comparisons](docs/measurements.md#compare-compact-journey-rows)
on the change based on `e698c5f` matched individual trips including
330 strict rejections on the three external networks. Compact responses
were 69–80% smaller there. CPU changed by under 2% and peak RSS rose
on two networks. The larger synthetic case reduced both. This measures
request and output costs, with no change to departure selection.

Passed the workspace checks, demo, Python checks, wheel installation,
loopback comparison, DuckDB table comparison and tests for cancellation,
unlinked origins, repeated deadlines and a Parquet group boundary.
Existing full results retain their schema. Rust clients matching
`TableRequest` exhaustively need the new variant.

### Trace timetable differences at street addresses

Compared 96 [address requests](docs/reference-checks.md#compare-ordinary-addresses-near-stations)
on `f100202` with OTP 2.10.0. Checked all 154 rides against GTFS,
170 platform walks against the journey and 42 latest departures by
forward replay. Separated [four large clock differences and six
one-sided results](docs/accuracy.md#trace-ordinary-street-endpoints).
Two unmatched walks crossed a component linked by pedestrian area
edges only in the reference graph. Physical access remains unverified.

Added a [regression](tests/stations/entrances.rs) for nonzero
connectors at the boarding, transfer and deadline thresholds.
Passed the workspace checks and demo. Routing defaults are unchanged.

### Prune direct walks and bicycle rides safely

The previous queue could stop at 111 seconds before visiting a
[station passage](crates/kernel/src/street/p2p/tests.rs) that reached
the same street in 92 seconds. Order the queue using a
[lower bound](ARCHITECTURE.md#direct-walks-and-bicycle-rides)
that accounts for shortcuts. For transfer geometry, retain a slower
prefix when it saves distance and charge the last partial edge.

[Direct comparisons](docs/measurements.md#check-direct-street-searches)
against `d45ba67` preserved coverage and clocks on 576 street and 288
transit requests. Tied geometry or distance changed on 55 street and
eight transit replies. First use can take longer. CPU and warm p95
still need separate checks on each input. Passed workspace checks
with 410 Rust tests, the demo, 24 Python helper tests, type checks,
25 installed-package tests, the comparison example and the HTTP
loopback check. Local results are under
`research-evidence/2026-12-29-direct-streets/`.

### Store street geometry without dropping coordinate bits

Compared [compact street columns](ARCHITECTURE.md#street-geometry-in-memory)
with `285432d`. Preserve the exact signed way IDs, split ranges and
intermediate coordinates. Count both ends of a pair together when
building adjacency, including the two occurrences of a self-loop.
The [measurement driver](scripts/measure.py) accepts a single inventory
request with no warm pass.

[Load peaks](docs/measurements.md#compact-street-geometry) fell by
8–37 MiB on the three graphs. The largest took about 5 ms longer to
open. The concurrent comparison records both the CPU cost of this
change and the combined result since `d81236b`. Build peaks varied
on the largest source. Verified 32 builds, file and memory round trips,
signed extremes, malformed ranges, all 417,600 matrix cells and exact
journey replies across 10,368 comparisons. Passed 404 Rust tests,
Clippy, the demo, documentation checks, 23 Python helper tests, type
checks, 25 installed-package tests and the loopback service. The
240-request reference panel and 810 additional routes stayed identical.
Local evidence is in
`research-evidence/2026-12-29-street-columns/`.

### Set five development priorities

Organized the [roadmap](ROADMAP.md#current-priorities) around resource
use, accuracy, network analysis, journey planning and distribution.
Separated the interim latency goal from the adoption criteria. Checked
the documentation links, workspace and demo. This plan changes no
routing behavior, interfaces or release status.

### Skip station walks that cannot improve a journey

Starting from `d81236b`, a [forward scan](ARCHITECTURE.md#station-transfer-rows)
can use a complete optimistic row to reject every candidate before
pricing a new walk. All accepted transfers still require exact rows.
Share one bitmap and slot directory across walking speeds. Reproduced
unnecessary pricing on the final platform before the fix. Compared
eager and cold results, concurrent windows and both sides of the
[last feasible transfer second](tests/stations/timing.rs).

All 2,592 native pairs, 1,080 additional policy requests and 240
[reference queries](docs/reference-checks.md#compare-exact-entrances)
kept identical responses. Verified 389 rides and 109 deadlines.
[Five process pairs](docs/measurements.md#skip-impossible-transfers)
used 10% less CPU at a fixed alternate speed and 19% less with changing
profiles. The slowest subsequent entrance request grew by 6 ms. With
four HTTP clients changing profiles peak RSS rose by 7.1 MiB. Checked
the Rust workspace, demo, regenerated fixtures, Python types, installed
wheel and loopback server. Local evidence is in
`research-evidence/2026-12-29-transfer-screen/`.

### Start or finish a transit walk at a mapped entrance

Added [exact entrance access](docs/stations.md#start-at-a-known-entrance)
to stop inspection, transit planning and journey clocks, starting from
`fdb4294`. Preserved the default street search, graph format and sampled
matrix model. Reproduced the one-second boarding and arrival boundaries
before the change. Checked gate direction, access profiles, overlapping
feeds, reload, snap limits, geometry and grid reuse at adjacent points.

The [three-network replay](docs/reference-checks.md#compare-exact-entrances)
checked 389 rides and 109 deadlines. Requested clocks agreed exactly in
52 of 86 shared journeys on C, up from two. Fifteen gaps grew and six
exceeded five minutes. [Street connectivity and preference controls](docs/accuracy.md#isolate-the-entrance-and-the-street)
distinguish the remaining cases. The [resource check](docs/measurements.md#measure-entrance-walks)
found similar peak RSS and slightly higher CPU in the default comparison.
The default replies also matched across 810 additional requests with
varying profiles, including 430 deadline checks. Verified the Rust
workspace, demo, Python types, installed wheel and one and four HTTP clients. Local evidence
is in `research-evidence/2026-12-29-entrances/`.

## 2026-12-28

### Keep complete upstream trees out of the public branch

Start at the first independently buildable version with selected
components. Verified the code, fixtures, attribution, author details
and parent order across 158 retained revisions including 32 merges.
Updated historical links to the corresponding revisions. Commit IDs
changed and signatures on the old merges cannot carry over.
A fresh full clone passed the [source checks](scripts/provenance).
Hosting services and earlier clones can retain old objects.

Compared the six upstream license and notice files byte for byte with
their originals. All 12 notice checks, 386 Rust tests and the example
passed. Verified that the history check rejects a merged branch that
adds and then removes the directory. See [older checkouts](CONTRIBUTING.md#working-from-an-older-checkout).
Local evidence is in `research-evidence/2026-12-28-source-history/`.

### License original contributions and record the public checkpoint

Applied [MIT](LICENSE) to Viafold's original work, kept the third-party
texts unchanged and aligned Cargo and Python metadata. The [checkpoint](ROADMAP.md#project-checkpoint)
links the last routing revision, limits, reproducible checks and open
investigations. No registry upload or release tag is part of this change.

Reviewed tracked files, reachable history, ignored inputs, dependency
notices, read-only CI and confidential reporting. The review before
the history change flagged synthetic credentials in an old test fixture.
Pattern checks cannot rule out every kind of sensitive data. Keep
external workloads outside the repository.

On macOS arm64, verified the local wheel's MIT expression, 14 license
files, executable permissions, dependency inventory and record hashes.
Four changes to declarations or notices in disposable copies failed
verification as intended. All 25 installation tests passed on each of
Python 3.11, 3.13 and 3.14. The loopback server and CLI agreed. Checked
Python lint and types, 386 Rust tests, 21 tooling tests, the embedded
build, examples and documentation. Compared `d383869` with `a987012`
on three inputs. All 288 route responses matched. Local notes are in
`research-evidence/2026-12-28-public-checkpoint/`. Per-platform
redistribution and upgrade checks remain open.

### Share station bounds across walking speeds

The reverse transfer search can reuse a directed lower bound. Keep
the exact forward charges, platform selection and graph format.
The [paired measurements](docs/measurements.md#alternate-station-clocks)
against `d383869` matched all replies. CPU fell from 15.474 to 1.158 s
for 12 alternating requests. Peak RSS rose by 0.5 MiB. At one fixed
alternate rate the first request improved but later cold rows raised
p95. Three more passes showed similar warm latency. Checked fallback
on a full cache, cancellation, reloads, all three clocks, the full
workspace and diagrams. Both optional clocks reproduced the 240
replies from `2ec0e2c`, 389 ride checks and 109 deadline replays each.

Also compared `2ec0e2c` and `d383869` on 810 additional synthetic
requests across three graphs. The same 546 journeys, 228 misses and
36 strict estimate refusals were returned byte for byte. All 430
successful deadlines reproduced the journey at the chosen second.
The following second failed the deadline or the strict policy.
Local summaries are in `research-evidence/2026-12-28-station-bounds/`.

### Reuse a verified forward search for route geometry

Keep the reverse clock bounds for a single journey. Probe the
successor first so a correct cutoff leaves the full path in the
current arena. Repeat the winning second after any later probe.
Compared with `ee5a5ca` in [paired release runs](docs/measurements.md#reuse-the-last-verified-journey).
All 288 route replies and 17,080 deadline cells matched. Individual
journey CPU decreased on the three graphs, most on headways (20%).
Four-worker matrix CPU on schedules rose from 0.212 to 0.220 seconds.

Replayed the original 240 comparison requests for both optional
station clocks against `2ec0e2c`. Each set matched all responses,
all 389 ride checks and both sides of 109 arrival cutoffs. Ran the
workspace, synthetic deadline cases, examples and diagram checks.
Local summaries are in `research-evidence/2026-12-28-deadline-witness/`.

### Trace stay-seated connections back to the first pickup

Follow incoming scheduled links from an eligible exit within the same
boarding round. Build one reverse permutation lazily, charge it before
cache admission and avoid allocating static rows filled with zeros.
Tested branches, a merge, cycles, missed connections, closed platforms,
midnight, strict events, worker reuse and direct routes. Ran workspace
checks, examples and diagram verification.

On the [deadline panels](docs/measurements.md#follow-through-services-backwards)
against `e3ff081`, all 17,080 cells and 288 route replies matched.
Median CPU on the station graph fell from 2.495 to 0.613 seconds per
1,372 cells. Peak RSS rose by 0.7 MiB. Single-journey CPU on the
other two graphs rose by 2.6% and 2.0%. Aggregates and notes are in
`research-evidence/2026-12-28-reverse-continuations/`.

### Predict the last boarding on frequency service

Extended the reverse timetable scan to exact departure grids and both
expected waits. Keep first and transfer readiness separate when one
margin is zero. Compare every eligible clock to the unbounded search,
including the selected steps immediately before and after the prediction.
Full forward verification still decides the result.

The [paired release measurements](docs/measurements.md#predict-deadlines-on-frequency-service)
against `2ec0e2c` matched all 18,452 cells and 288 route replies.
On the frequency graph, median CPU for 1,372 deadline cells changed
from 5.681 to 0.568 seconds with zero margins and from 7.596 to 0.611
with mixed margins. Single journeys had a higher p50 and lower p95.
Checked the full workspace, examples, diagrams, one-second headways,
loops, mixed timetables, strict times and worker independence. Local
aggregates are in `research-evidence/2026-12-28-reverse-headways/`.

### Keep station walks in milliseconds

Added two optional [station clocks](docs/stations.md#choose-how-station-walks-are-timed)
for individual lookups, journeys, passenger loads and journey matrices.
The default keeps whole seconds per step. Format 8 retains the
original GTFS lengths and lift level spans. Reading and saving a
format 7 graph still preserves its version. The first comparison
found one-millisecond errors from stored lengths. A second check
isolated missing endpoint coordinates. The final [edge replay](docs/reference-checks.md#compare-station-walking-times)
matched 6,454 elapsed times in the OTP 2.10.0 JAR on Java 25. Seven
journey differences over five minutes remain on the station panel.

On the [native workloads](docs/measurements.md#compare-native-journeys)
compared default release builds with `72bf1d7` in four process pairs
per network and three passes of 96 routes. All 288 responses matched.
Median CPU seconds were 0.505 → 0.495, 2.691 → 2.737 and 0.661 → 0.652.
Peak RSS changed by less than 0.6 MiB. Warm p95 on B rose from 18.28
to 18.78 ms. A separate three-pair test of the format change on C
added 38,144 bytes to 226,522,592 bytes. Median CPU was 15.25 → 15.13 s,
elapsed 15.43 → 15.62 s and peak RSS 1,059.27 → 1,060.08 MiB.
These comparisons do not establish an overall speed improvement.

Checked corrupt and legacy graph sections, direction, boarding at
the last second, profile restrictions, speed and policy changes,
both query directions, repeated windows, the CLI examples, Python
installation and HTTP. Local aggregates and reproduction notes
are in `research-evidence/2026-12-28-pathway-clocks/`.

### Choose when a transfer margin starts

Added [`after_minimum`](docs/protocol.md#calendars-and-transfer-rules)
to detailed requests and retained the previous default. Compared
240 [reference requests](docs/reference-checks.md#separate-the-passenger-margin-from-a-published-minimum)
on the three original panels. Nine gaps narrowed and none widened.
A larger margin can still cost a feasible connection. Checked the
[one-second boundary](tests/service.rs), combinations with a walk,
a station ban and a trip selector, reloaded graphs, deadlines,
threaded matrices, Python wheels and the loopback server.

Compared the default release build with `a6cd309` on the same host
and with the [native settings](docs/measurements.md#compare-native-journeys).
Three fresh processes per build each ran three passes of 96 requests
on each of three networks. All responses matched. Median CPU seconds
were 0.519 → 0.509, 2.702 → 2.697 and 0.673 → 0.672. Peak RSS changed by
under 0.2 MiB. On C the warm p95 rose from 3.69 to 3.77 ms. This run
does not establish a performance gain. Evidence including elapsed times
is in `research-evidence/2026-12-28-transfer-margin/`. Ran the full
workspace checks and installed Python checks on 3.11, 3.13 and 3.14.

### Check rides independently of route selection

Added the [static GTFS audit](scripts/audit_rides.py), synthetic
[tests](scripts/test_audit_rides.py) and a stream check in CI. Verified
the commands, local links, Python checks and 966 selected rides on three
graphs. The audit checks bounds for distance interpolation. It cannot
certify an actual headway departure.

Compared 96 synthetic queries on a third network using `a6cd309`
and OTP 2.10.0. Checked all 500 selected rides from the three search
configurations against published calls, verified all 44 Viafold
deadlines and [replayed walks](docs/accuracy.md#check-the-request-horizon).
Enforcing the two-hour limit from the requested clock ruled out one
apparently one-sided result. A wider reference search window explained
the remaining coverage differences on this panel and two on the
[headway panel](docs/accuracy.md#check-the-eight-one-sided-requests).
These are separate diagnostic runs. Keep the original counts intact.
See the [comparison](docs/reference-checks.md#journeys-through-mapped-stations)
and `research-evidence/2026-12-28-source-audit/` for aggregate results.

### Trace one request through the kernel

Replaced the network overview with a [trace](ARCHITECTURE.md#trace-a-request)
of the calendar view, the worker arrays and the three result types.
Instrumented a temporary build of `4fdf34d` to read the stop-major
durations and selected predecessor indices. Compared the
[street index](ARCHITECTURE.md#street-directions) with a full edge
scan in that build. The synthetic rows illustrate one trip and one
adjacency slice. Slot numbers can change on other searches.

The [renderer](scripts/render_examples.py) checks both traces against
three CLI queries. [Diagram tests](scripts/test_diagrams.py) derive
the index from edge pairs. Ran workspace checks, examples, Python
checks and contrast tests. Checked 22 SVGs for label collisions,
and eight Markdown pages at eleven widths from 320 to 1,440 pixels
in both themes in Chromium and WebKit. Other viewers can fall back
to the wide layout. Local evidence is in
`research-evidence/2026-12-28-execution-diagrams/`.

### Show how one graph serves different searches

Redrew the [architecture](ARCHITECTURE.md), station paths, fleet
schedule, transfer and passenger flows. Documented optional graph
storage and the distinction between sampled times and journey clocks.
Checked the [transfer events](scripts/check_docs.py), traversal times,
vehicle rows and running counts against the synthetic timetables.
The [renderer](scripts/render_examples.py) maintains an embedded
dark palette and preserves the original colors for print.

Ran workspace checks, Rust examples, Python checks, contrast tests
and [diagram tests](scripts/test_diagrams.py). Local Markdown renders
of eight pages in Chromium and WebKit passed at eight widths from
320 to 1,440 pixels in both color schemes. Checked labels in all
20 SVGs. Other viewers can use the wide, light fallback. Evidence
is in `research-evidence/2026-12-28-technical-diagrams/`.

### Bound forward probes by the last usable service

Kept two stop clocks per complete reverse row under the existing
memory limit. [Differential tests](crates/kernel/src/options/search/sweep/tests.rs)
check the winning steps, times, boardings and walks against unbounded
search. Checked a strict 64-clock batch in both orders, the workspace,
examples, diagrams and minimal build.

All [17,080 arrival cells](docs/measurements.md#discard-connections-that-miss-a-deadline)
and 288 individual replies matched the previous engine. Scheduled
one-worker CPU fell from 0.750 to 0.191 s. The two other panels
showed small increases in CPU and peak memory. Local aggregates
are in `research-evidence/2026-12-28-deadline-limits/`.

### Open the source repository for public viewing

Changed the visibility of the [repository](https://github.com/ToniFdezG/viafold)
and verified anonymous access to the repository metadata and README.
Enabled [private reporting](SECURITY.md). Reviewed reachable files,
commit metadata, third-party notices and workflow permissions at
`9503321`. The source history was unchanged at that point. Pattern checks cannot
exclude every form of sensitive information.

Updated the [source installation](docs/installation.md) and contribution
guides. Removed the upload step that only ran on a private repository.
Tests still build and install platform wheels on the runner. Kept the
license grant and package registry restrictions unchanged. Verified
the example, source policy, documentation links and build locally.

### Share directed walks across matrix cells

Prepared bounded, immutable endpoint clocks and distributed whole
columns when possible. The [projection tests](crates/kernel/src/itinerary/options/clocks/grid/cache.rs)
cover two distinct points with the same projection, changed budgets
and policy, graph reload and clock reuse. Checked direct walks
against point routes, concurrent calls, chunks and cancellation.
Ran the workspace checks, examples, diagrams and minimal build.

All 34,160 cells across [eight configurations](docs/measurements.md#reuse-walks-across-matrix-cells)
matched `5604339`. Four-worker deadline CPU on the scheduled panel
fell from 3.084 to 0.900 s. Headway departures used 0.4 MiB more
peak memory. Repeated layouts benefit most. Local aggregates are
in `research-evidence/2026-12-28-matrix-walks/`.

### Share reverse predictions across origins

Kept one bounded set of boarding clocks per worker and destination.
[Forward checks](crates/kernel/src/options/search/reverse/tests.rs)
cover intermediate transfers, strict service, missed connections,
empty frontiers with a direct walk and cancellation. Compared
individual journeys, one-origin chunks and three concurrent workers.
Ran the workspace checks, examples, diagrams and minimal build.

All 8,400 cells from three [deadline panels](docs/measurements.md#share-deadline-predictions)
matched `5b2ce41`. On scheduled service CPU fell by 36% and median
peak memory rose 1.3 MiB. Headways and station walks remain costly.
Local aggregates are in `research-evidence/2026-12-28-deadline-predictions/`.

### Skip inactive frequency periods

Added [bounds for active service periods](ARCHITECTURE.md)
without changing persisted trips, draw order or tie breaks. Checked
both wait models and strict events against exhaustive scans with
overlaps, out-of-order templates, exact boundaries and overnight trips.
Ran the workspace checks, example suite and diagram verification.

On three graphs all 288 distinct [native requests](docs/measurements.md#skip-inactive-headway-periods)
returned identical bytes to `304ef32`. The headway server workload
used 17% less warm CPU under the default policy and 13% less under
the full interval. Peak changes went in both directions. The third
graph's native p95 rose 0.05 ms. Kept aggregate checks under
`research-evidence/2026-12-28-service-periods/`.

### Run the headway example on the intended timetable

The first CI run after adding the JSON request exercised it on the
two-bus graph. Reproduced the resulting missing candidate locally.
Kept that manual's scheduled assertions and moved the request next
to its illustrated example. A [dedicated test](tests/frequency_wait.rs)
loads the headway fixture and checks the published request, arrival
and estimate flag. Re-ran both manuals after the documentation edit.

### Separate service assumptions from endpoint differences

Rebuilt the OTP 2.10.0 graph from the same six projected feeds and
street extract as network B. The [72-query check](docs/reference-checks.md#journeys-on-a-network-with-headways)
found 64 common results. On `304ef32` the full-headway setting
reduced the median absolute gap from 341 to 69 seconds. Independent
source checks covered 334 selected rides across all three methods.
[Forward replays](docs/accuracy.md#replay-the-deadline-as-a-departure)
met 28 of 31 deadlines one second later in OTP. Recorded access
restrictions and unresolved differences. Network A retained all 72
selected outcomes.

Compared three processes and five passes per method. The paired
default route used 4.5% more warm CPU than `737cdb3`. Do not treat
different answers as equal work. Verified each repeated endpoint,
the test windows and documentation links. Local aggregates and
checks are in `research-evidence/2026-12-28-frequency-waits/`.

### Choose the wait model for headway service

Implemented an optional [full interval](docs/protocol.md#frequency-waits)
in both detailed pattern scans. Deadlines, alternatives, paired clocks
and assignment use the same boarding time. Published trips keep their
exact departures. Added the selected rule to ride evidence, wired the
Python type and included a [worked diagram](docs/computations.md#estimate-a-wait-between-vehicles)
for the first-stop dwell fixtures.

Reproduced three rejected requests before implementing the policy.
Verified 356 Rust tests, including enumeration around period changes,
ties, deadline inversion, strict estimates and shared graph reuse.
Checked the examples and diagrams, documentation, Clippy, Ruff and mypy.
The private wheel passed 24 checks under each of Python 3.11, 3.13
and 3.14 and agreed with the HTTP service on loopback. A bad rule
returns HTTP 400 before dispatch. The existing half-headway model
keeps its inclusive estimated end and historical offset. A full
headway is a planning allowance, never a service guarantee. Local
checks and diagrams are in `research-evidence/2026-12-28-frequency-waits/`.

### Explain the calculations with reproducible diagrams

[What it computes](README.md#what-it-computes) groups journey times,
access to places and transit operations. The
[illustrated guide](docs/computations.md) follows the synthetic
transfer through street projection, boarding, departure sampling,
reach, opportunity weighting and passenger loads. The
[renderer](scripts/render_examples.py) checks four SVG diagrams and
their narrow variants against a fresh CLI build. A separate formula
check covers nearest ranks and the five decay rules. CI also runs
the catalogue and assignment examples. The manual test now checks
the actual page contents and next keys of both catalogue operations.

Verified 350 workspace tests, documentation, examples, Ruff and mypy.
Offline Chromium and WebKit selected the expected sources on local
Markdown previews at 390, 640, 641 and 1,100 pixels. Checked the
diagram labels for clipping and overlap. GitHub's presentation can
differ from these local previews. Screenshots and checks are under
`research-evidence/2026-12-28-computations/`.

The first Linux check differed on the 20-minute contour. Reproduced
the difference using both contour traversal orders on the same host.
All three bands agreed at full precision after rotating the rings
and sorting the polygons. Updated the renderer and added tests for
repeated vertices, interior rings, winding and closure. The API
still returns the original geometry and vertex order.

### Compare sampled windows with r5r

On the same `bb26fa3` archive and prepared graphs as the previous
[reference check](docs/reference-checks.md#additional-window-and-percentile-checks),
seven configurations agreed on 1,123,200 distinct cells with r5r
2.5.0, including 184,187 absent and 4,914 zero values. Repeating
the second case with one thread matched all 208,000 cells. Kept two
weekend dates with reduced service. These are fresh accuracy checks
on projected timetables, without resource measurements. Verified
the ordered digests, counts, links and diagram metadata. Local
reproduction notes and aggregate results are in
`research-evidence/2026-12-28-departure-windows/`.

### Discover stops, lines and import exclusions

The [catalogue](docs/catalogue.md) reads one graph and returns bounded
pages in Rust, Python, the CLI and HTTP. Cursors preserve ties and
must still match the active filters. Retained patterns explain service
by date, stop or route. An unplaced indoor node no longer needs a
coordinate to appear in an inventory. Static import exclusions appear
in `info` by feed, without file paths.

The [independent comparison](docs/reference-checks.md#stop-and-line-inventories)
covered eight feeds, 36,433 locations and 1,228 lines. On the combined
graph, 131 trips without calls and 2,711 with a backwards hop explained
the raw differences in trip counts. Checked every retained line and
location and 109 sampled line-to-stop lookups. Paging uses bounded
storage but scans the selection again. Run a full export against
a fixed snapshot. Local aggregate results and reproduction notes
are under `research-evidence/2026-12-28-transit-catalogue/`.

The full workspace passed 350 tests including documentation. Native
line coverage was 95.25% for the library, 83.52% for adapters and
81.34% for the kernel. Checked Clippy, Ruff, mypy, regenerated fixtures,
guide links, Rust and Python examples, 23 installed-package checks
each on Python 3.11, 3.13 and 3.14 and loopback HTTP with live refresh.

### Validate feed reports on graph reload

A damaged graph with a valid checksum could lose a feed report or
misstate the reasons for excluded trips. Reproduced the missing-report
case before changing the [reader](crates/kernel/src/transit/saved.rs).
Reject inconsistent lengths, disagreements for individual reasons
and count overflow. The graph format and writer output are unchanged.
The kernel suite passed 114 unit tests and seven documentation tests.
These checks establish internal consistency only. Reconcile source
files separately.

### Track adoption criteria and repeat reference checks

The [roadmap](ROADMAP.md) separates verified workloads, current work
and remaining adoption decisions. The [comparisons](docs/reference-checks.md)
use a clean build of `bb26fa3`. Against r5r 2.5.0, four alternating
pairs on each of two networks agreed on all 291,200 distinct cells
including 1,274 zero values and 47,973 missing cells. In three rotations
of five passes each, OTP 2.10.0 returned a journey for 65 of 72 requests
and Viafold for 62. The 61 shared successes still included eight endpoint
gaps above five minutes. These private projected schedules establish
neither general equivalence nor production readiness. Verified the
documentation links, diagrams, counts and selected clocks. Local evidence
is under `research-evidence/2026-12-28-reference-checks/`.

### Compute station transfers on demand

Reuse base distances. Calculate the complete outgoing row for a marked
origin at the requested speed, with one shared workspace and sparse
street labels. Keep cache publication independent of expired callers.

Workspace, example and minimal build checks passed. The [comparison](docs/measurements.md#compare-station-transfers-at-different-walking-speeds)
matched 109,299 ordered transfer rows, 240,372 matrix cells, 216 detailed
responses and three graph build pairs. The panel with timed station
edges used 0.915 instead of 2.828 CPU seconds and peaked at 334.4 MiB
instead of 336.8. The first transfer after a direct query may take
longer. The two controls had no timed transfer origins.
See `research-evidence/2026-12-28-station-rows/`.

### Share block identifiers and trip headsigns

Keep immutable trip IDs and share repeated optional strings. Validate
presence and character boundaries before borrowing the serialized
columns. Group blocks by their actual feed and text after eviction.

The workspace and examples passed. The [comparison](docs/measurements.md#compare-trip-label-storage)
matched fresh builds and round trips, 1,218,961 fleet runs, 216 detailed
responses, 221,892 matrix cells and 14,806 ordered assignment rows.
Loaded median RSS fell by 3.1 to 27.8 MiB. CPU differences varied,
including a 1.5% increase on the largest fleet report.
See `research-evidence/2026-12-28-trip-labels/`.

### Share identical timetable columns

Store arrivals and departures together when every call agrees.
Use the same representation for selected timetables in both scan
orders. Preserve the format, full signed seconds and per-event evidence.

The workspace and examples passed. The [comparison](docs/measurements.md#compare-timetable-storage)
matched three graph builds and round trips, 221,892 matrix cells, 216
full itinerary responses and 14,806 assignment rows. Loaded RSS medians
fell by 2.7 to 22.7 MiB. Matrix peak reductions ranged from 4.8 to
28.5 MiB. CPU changes varied, including a 0.7% increase on one panel.
See `research-evidence/2026-12-28-event-times/`.

### Compare demand with vehicle capacity

Add opt-in comparisons by trip, route and direction, mode and default.
Keep unidentified headways and missing capacities separate. Count
occupied spans without serializing every run when only summaries are
requested. The model does not deny a boarding or reroute passengers.

Checked the workspace, Rust example, Python types, installed wheels on
Python 3.11, 3.13 and 3.14 and loopback HTTP. An [independent reader](docs/measurements.md#verify-vehicle-occupancy)
matched 5,129 occupied run segments and 305 line groups on three
graphs with synthetic demand and capacities. All original fields
were preserved. See `research-evidence/2026-12-28-capacity/`.

### Reduce per-worker memory in detailed searches

Replace per-stop vectors with linked indices inside the label arena.
Group live boarding candidates in stable order without sorting tuples.
Reuse the sampled router's pattern marks and the round buffer.
[Reference checks](crates/kernel/src/options/search/frontier/tests.rs)
cover 4,096 insertions, stale marks, ties and empty rounds.

Verified the workspace, examples and [process measurements](docs/measurements.md#compare-search-workspace).
All 14,806 ordered assignment rows and 216 complete route responses
matched. The largest observed median peak reduction with four workers
was 2.2 MiB. Single-worker RSS differences were below one MiB.
Aggregate evidence lives in `research-evidence/2026-12-28-frontier/`.

### Share timetable scans across departures from one origin

The [batch planner](crates/kernel/src/itinerary/options/clocks/batch.rs)
reuses a walking tree and one time-only search per departure on eligible
groups. Strict misses get a separate estimate probe. Deadline and
transfer replay searches retain pair-specific pruning. Added tests
against single journeys, identical coordinates, transfer restrictions,
mixed windows, cache overflow, two feeds and every assignment row.

Ran the workspace checks, examples and [release comparisons](docs/measurements.md#compare-shared-departures).
Verified 4,096 generated comparisons on eight synthetic timetables
against unpruned pair searches. The three 40 × 40 studies used 57%,
72% and 39% less process CPU. Peak memory changed by up to 1.6 MiB.
An earlier version regressed on station transfers. Use reverse bounds
from the actual destination set and repeat only affected pairs with
their own bounds. No workload-size cutoff is used. Local evidence lives in
`research-evidence/2026-12-28-departures/`.

### Remove the round trip from a point to its own street projection

A failing fixture charged 110 seconds to reach the original coordinate
and rejected a zero-second direct budget. Detailed journeys now retain
the validated snaps and a single zero-length leg. The change applies
to departures and deadlines in all four modes. Distinct input points
still pay for both connectors even with identical projections. Sampled
matrix behavior stays unchanged.

Checked the [regression](tests/coincident.rs), full workspace, examples
and [external panel](docs/measurements.md#compare-passenger-assignment).
All 120 results matched the updated detailed reader. The sole change
in classification was the previously unreachable identical pair.
The projected graphs and loaded transit segments did not change.
Local evidence lives in `research-evidence/2026-12-28-assignment/`.

### Assign weighted passengers to service

Added [assignment](docs/assignment.md) to Rust, Python, the CLI and
HTTP. The sparse reader preserves the selected trips and source dates
and measures demand by vehicle, pattern, line and platform. The worked
example and flow diagram reconcile 18.25 transit riders, 13 transfers
and 31.25 boardings. This first method assumes available capacity.

Verified 311 Rust tests, including 1,024 random interval sweeps,
the documentation examples, the minimal build, Clippy, Ruff and mypy.
The wheel passed 21 installed checks on Python 3.11, 3.13 and 3.14,
the Python example and the HTTP comparison. Local LLVM line coverage
was 94.73% for the library, 83.66% for adapters and 80.46% for the kernel.

[Matched inputs](docs/measurements.md#compare-passenger-assignment)
gave the same outcomes and transit time components as 120 detailed
queries. Against the separate minute reader the process peaks fell
from 983 to 84 MiB and 2,333 to 317 MiB. The initial resident calls were
slower. A repeated off-street endpoint exposed a connector round trip.
Keep the measurement as a baseline for the endpoint correction.
Local evidence lives in `research-evidence/2026-12-28-assignment/`.

### Read exact selected rides for sparse travel demand

The Rust [sparse reader](docs/advanced.md#trace-sparse-journeys)
takes one time window per ordered pair. It collects the chosen ride
labels during the search, keeping the winning vehicle across deadline
probes. Tests cover a missed later probe, a linked bus and train, a
repeated stop, frequency service, event policy, thread counts, reload
and cancellation.

Verified the workspace, examples and minimal build. [Four alternating
pairs](docs/measurements.md#compare-ride-traces-with-full-itineraries)
matched the full reader for all 240 results and all 377 rides. These
are two output paths from the same search. Retained aggregate results
and procedure in `research-evidence/2026-12-28-traces/`.

### Preserve exact geometry while cutting long lines

Borrow existing cuts, skip distant segment groups in source order and
reuse one line and a bounded table of exact trigonometric results.
[Five alternating pairs](docs/measurements.md#compare-shape-distances)
agreed on all 106,733 stop calls, 3,856,473 vertices and the speed,
distance and vehicle-km fields for 1,549 groups. The largest first
service report fell from 774 to 269 ms. On the smallest input the
median process peak rose by 0.1 MiB. The third graph had no service
on the selected date.

Verified 297 Rust tests, docs, Clippy, examples, the minimal build,
20 package checks on each of Python 3.11, 3.13 and 3.14 and loopback
HTTP. All 216 stream replies across three routing profiles matched
byte for byte against the prior build, including 30 without a journey.
Local evidence lives in `research-evidence/2026-12-28-shapes/`.

### Verify proposed and completed merges

Scoped the push trigger to `main`. Pull requests keep all three Linux
jobs and manual builds have a separate concurrency group. This removes
the duplicate branch run observed on the first two pull requests. A
standalone topic push now needs a pull request or a manual run for CI.
Checked the workflow structure, unchanged jobs and local documentation.
Documented how to verify the merged commit and remove only its unchanged
topic branch in the [contribution guide](CONTRIBUTING.md#integrating-a-change).

### Expose service studies on the resident engine

Added typed Rust and Python requests with streamed responses on the CLI
and HTTP. The default fleet response retains only route and network
summaries. Exclusion notices and optional per-run details count toward
the terminal frame. Checks cover invalid bands and grids, a disconnected
sink, cancellation, filter scope, the two manual examples, the installed
wheel and HTTP parity. The policy still measures one service date.

Verified 291 Rust tests, strict mypy and 20 installed-package checks
on each of Python 3.11, 3.13 and 3.14. Replayed all 1,202,280 runs from
two external projected timetables through the installed client. Both
independent sweeps agreed on peak, first peak second, distinct vehicles,
line counts and all 936 grid values. The larger input includes 1,139,394
headway-only occurrences, so its counts are estimates. See
`research-evidence/2026-12-28-service/installed.ndjson`.

### Measure scheduled service and assign vehicles

Added compressed frequency bands, a bounded cache of exact pattern lengths
and chronological fleet accounting. The [example](examples/service.rs)
checks three turnaround policies. The network distinguishes the peak in
service from all vehicles assigned. Explicit blocks can cross lines.
A one-call dwell now has a separate exclusion count. A zero-duration
run with two or more calls stays visible and occupies no elapsed time.

Checked 2,048 expanded period combinations, graph reload and scenario
isolation, feed scope, late connections, cancellation and synthetic
fixtures. Compared two external networks using projected service.
The matched inputs agreed on 1,549 directional groups for trip counts,
first and last departures, maximum gaps, duration quantiles and running
seconds. All 299,328 five-minute vehicle counts agreed. The second raw
input included two one-call trips. After excluding them in both inputs,
88 shared blocks and four simultaneous turns explain the difference
in total assigned vehicles. See [measurement details](docs/measurements.md#service-and-fleet).
Local records are in `research-evidence/2026-12-28-service/`.

### Use routed costs for site selection and catchments

Connected both studies to the resident engine, command line, HTTP
and typed Python package. Single sampled slices retain whole minutes.
Detailed departures and arrival deadlines use integer seconds and
report estimates. A strict pair requiring an estimate fails the study.

Verified 275 Rust tests including the two new protocol examples, a
one-second coverage boundary, capacity, errors, cancellation, predicted
events, route chunks and non-default worker counts. Checked Ruff, strict
mypy and 18 installed-package tests on each of Python 3.11, 3.13 and
3.14 with a local HTTP server on macOS arm64. Enumerated 165 subsets
on each of six synthetic planning cases across two external networks.
The selected coverage and supply checks agreed on 3,840 input costs.
The comparison checks the decisions on the supplied times. Many
detailed trips required estimates.

### Plan facility locations and compare local supply

Added four siting models, capacity limits, distance pairs, group budgets
and two-step floating catchments. Integer matrix rows feed sparse site
columns directly. Decimal tables preserve the original costs. Cached decay
weights retain the same rounding and cutoff semantics as the full pass.

Replayed 20 external tests on a disposable crate. Four alternating
process pairs on each of three synthetic workloads matched the reference
in selected sites, assignments and supply indices. The first prototype
used 50 ms CPU and 99 MiB peak for a 4,096 by 1,024 input at 95% density.
Reserving each column once lowered peak usage to 66.7 MiB at 50.5 ms.
Measurements include input construction and exclude routing.

Added an optional proof for uncapacitated maximum coverage. All 2,048
tiny cases matched exhaustive enumeration. A new zero-distance test
caught the pole and antimeridian cases. All 12,679 pair indices
agreed on a polar test. The original formula produced tiny positive
distances for points at the same pole. The external distance assertion
passed after accounting for these exact zeros. The search now visits
occupied column ranges only. All 270 Rust tests including documentation,
the clinic example, Clippy, local links and the demo passed.

### Separate independent comparisons from the package

Removed the secondary routing dependency from the test graph. Recorded
the [independent rows](tests/reference/README.md) for all previous
synthetic cases, including unlinked points, repeated times, diagnostics
and sparse surface cells. Kept an exhaustive two-ride witness. The
[native matrix check](docs/measurements.md#compare-native-routers)
compares independent calls and a batch in separate processes using
one saved network. The route driver still requires exact bytes unless
the caller explicitly requests a coverage study. External comparisons
stay with the research data.

Moved the original notices unchanged and verified their checksums and
packaging entries. Reviewed all direct dependencies. Updated current
source references and recorded the upstream revisions.
Checked the independent builds, 260 Rust tests including documentation,
five Python comparator tests, both route modes, three matrix rounds,
53 regenerated inputs, the demo, linting, types and links. The saved
reference rows cover synthetic cases only.

### Measure identical Viafold queries and compare coverage across engines

Added a native stream comparison for synthetic requests. It checks full
response bytes across Viafold revisions. In cross-engine mode it separated
coverage from the chosen arrival or departure time. The report excludes
requests, raw results, paths and individual response hashes.

Exercised both modes with a generated PBF, the two-ride feed and an
independent command-line planner. Checked four Python tests, lint, formatting, strict typing and
documentation links. CI uses the self-comparison and synthetic contract
tests with no external engine. On the private workload, the reference used less CPU
and Viafold used less peak memory. Those comparisons are now archived
with the private workload and include unmatched queries.

### Avoid impossible direct walks in journey matrices

Retained the fixed-point extent of each origin's reached vertices
and its street edge ID. Skip a direct walk only if the completed
access clock covers its budget and neither end of a different street
can be reached. The worker keeps at most 1,024 extents.

The workspace and demo passed with a street-only comparison of 640
cells, including repeated origins, turns and different direct limits.
Four alternating pairs of release processes on three private networks
matched all 5,408 in-network workload cells per revision, including
missing journeys. A separate off-network workload matched 1,024
missing cells. Three pairs with nearby points and a longer direct
budget also matched. See the [experiment](docs/measurements.md#when-a-matrix-can-skip-a-walk).

### Predict the last departure by scanning services backwards

Added a reverse scan over marked patterns. The forward solver checks
the proposed boarding boundary and its successor. A contradiction
reduces the interval for exact refinement. No itinerary is shifted.
Headways and through services keep their existing search.

Checked synthetic schedules, loops, directed transfers and event
evidence against unpruned forward queries. Verified early, late,
missing and accurate predictions at every cutoff on a short interval.
The workspace and demo passed. Four alternating pairs on a private
network matched all 1,440 responses per revision. For 480 shifted
arrival deadlines the median CPU went from 1.018 to 0.867 s, elapsed
from 1.027 to 0.875 s, and peak RSS stayed at 92.5 MiB. For 120 new
deadline pairs CPU went from 0.394 to 0.361 s. Nine policies on the
existing 72-query comparison also kept the same results.

### Share lower bounds across clocks for a repeated destination

Stored exact stop bounds on the active service index. Charged stop
walks and every additional input to the reverse search must match.
A wide value bypasses storage. No timetable labels, vehicles selected
by a query or complete journeys are reused.

The workspace and demo passed with tests that compare fresh, shared
and unpruned search. Three alternating release pairs matched all 912
responses per revision on one private network. The 288 queries with
shifted clocks used 0.432 s median process CPU and 88.2 MiB peak RSS,
previously 0.556 s and 88.5 MiB. The 120 fresh pairs used 0.391 s
versus 0.390 s. One pass over 72 fixed requests increased from 0.243
to 0.259 s. First visits still calculate the full bounds.

### Reuse exact street walks across service clocks

Reused raw walking legs and the union of their predecessor paths on
one immutable graph. Later queries still price the station, select
vehicles and reconstruct their own journeys. After startup, only
repeated keys enter the 2 MiB FIFO. Documented its lifetime, memory
overhead and the sensitivity of projected positions.

Compared complete output bytes for 912 requests per revision in
four alternating pairs of release processes on one private network.
The 288 queries with shifted clocks used 0.537 s median CPU after
the change and 0.860 s before, with 88.4 and 86.3 MiB peak RSS.
On 120 new pairs, CPU was 0.376 and 0.375 s, respectively. Neither
run measured live passenger traffic. The workspace and demo passed,
including trace reconstruction, memory limits, eviction, cancellation,
concurrent plans and serialization after use.

### Expand a time-limited pedestrian edge only once

Kept the original heap, predecessor records and equal-cost order.
An arrival immediately after a link leaves other links available to
a later unrestricted arrival. Other modes and intersection-aware
walks keep the full edge search.

Compared forward and reverse state arrays on three synthetic networks,
including stair costs, directional access, stations and
equal-time cycles. The workspace and demo passed. Two alternating
release pairs matched complete responses for four workloads. On a
private network the fixed 72-query workload used 0.25 s median CPU,
down from 0.35 s. Its two peak RSS samples were both under 87 MiB.
These values include loading.

### Skip impossible direct walks after transit access

Used the reached street vertices as a necessary condition for
walking to another segment. A shared segment or a larger direct
budget still runs the original search. When either list of transit
stops is empty, the remaining choice is the direct trip.

Compared 360 combinations against the street-only planner, then
the full workspace and demo. Two alternating release pairs matched
response bytes across 72 fixed queries, 120 fresh pairs and 360
mixed requests. On the 120 fresh pairs median CPU fell from 0.76
to 0.55 s. Peak RSS stayed near 87 MiB. A feasible walk can still
require an extra search while the access and egress trees are live.

### Measure graph construction on immutable inputs

Added a CLI comparison that alternates order and rejects missing,
empty or differing graphs. Tested all access profiles, an incompatible
graph, failed commands and missing output. Checked Python types, local
links and CI invocation on the fixture. The [build study](docs/measurements.md#compare-graph-builds)
reports 48 release builds on three private regions, including both
street-only and scheduled networks. The measurements cover import and
serialization. They do not measure warm route latency.

### Organize guides around transport questions

Added a task index, an end-to-end tutorial and a migration guide
linking to the routing decisions in four pinned source trees. Verified
the CLI streams, the Rust client, both Python examples, local links
and the timetable diagram. The installed package checks now repeat
the line closure and exact arrival boundary on Python 3.11, 3.13 and
3.14. Type checks cover the examples. The tutorial uses synthetic data.

### Bound GTFS decompression and carry unfinished CSV fields

Replaced full CSV table inflation with at most 128 KiB of output
buffer, including the 32 KiB of DEFLATE history. The compressed input,
records, column storage and Flex geometry still require memory.
Reproduced and fixed an arithmetic overflow when the ZIP64 directory
claimed an impossible compressed size. A failed tail still rejects the
archive after any rows already delivered.

Checked stored and deflated entries, bad distances and lengths, split
CRLF, quoted fields, malformed UTF-8, field and column limits, the
workspace and demo. An independent local comparison with the previous
reader matched 100,000 generated byte strings at five block sizes.
All 50 fixture diagnostics agreed. No graph format change.

### Compile timetable rows during validation

Passed the decoded shape points and calls from the validator to the
graph compiler. Removed the second parse and the extra build thread
for these tables. Kept the direct loader for explicitly unchecked
imports and retained the diagnostic order for rejected archives.

Compared 21 checked and direct builds, every validation result on 50
fixture archives and three full local graph digests against the prior
reader. Checked entry and total limits, the workspace and the demo.
Single local runs used less CPU on large timetables but the overlap
of typed rows raised peak RSS by 1–4%. Archive expansion still held
an entire table at once.

### Compact stop calls and shape coordinates

Grouped calls by trip and points by shape, resolving duplicate rows
without combining fields from different occurrences. The validator
keeps only the sequence evidence needed to detect a single-point
shape. Replaced per-clock vectors with a three-component parser.

Checked shuffled duplicate sequences against the earlier loader and
the original kernel, 5,000 generated rows against ordered maps, 8,640 clock strings,
shared diagnostics, the stricter linked-trip rule and the full suite.
Reproduced 53 fixtures. Three local release builds with GTFS matched
the saved bytes of the previous revision. These inputs do not exercise
all possible feeds. No format or validation policy change.

### Compile street attributes while reading OSM

Kept way-level flags, costs and compact node data instead of every
tag string. Reused segment nodes, geometry and coordinate buffers.
Retained parking and turn member data in the original order. Checked
the workspace and demo, three street modes against the reference, clipped
ways, barriers, signal changes and turn restrictions. Eight pairs of
local builds on three extracts produced byte-identical graphs. Peak
RSS on the street-only inputs fell by 37–44% in single pairs. Feeds
added their own build cost. No graph migration.

### Native comparison with the original kernel

The [comparison driver](scripts/compare_kernels.py) runs each Rust
variant in a fresh process, checks feed order and every output digest,
and separates compilation, build, load and calls. Added a synthetic
CI run without timing thresholds. Checked the release and debug
executables, four fixtures, one and ten departures, output redaction
and invalid inputs. Ran Python checks, the workspace and the demo.
The [measurements](docs/measurements.md#native-results-on-two-networks)
use two external networks. Timings are local and the underlying
workloads are private. The original kernel was a development dependency for that run.

### Boarding thresholds and repeated stops

Compute the boarding list once per pattern, bound the period search
and merge vehicle arrivals by call position. Keep the ordinary path
for clocks outside the safe range and for path reconstruction.
Added [individual draw checks](crates/kernel/src/transit/raptor/grouped/tests.rs)
and a [loop timetable](scripts/make_timetables.py) with crossing profiles,
repeated stops, boarding restrictions and short periods. Preserved
the first vehicle's one-second boundary, even for zero-duration legs.

Reproduced all 51 synthetic archives and street extracts. Checked
the workspace, demo, Python tools and reference point, grid and
accessibility comparisons. Six alternating process pairs on each of
six local workloads returned identical stream bytes before and
after this change. On one frequency network median CPU fell by 17%
on a 40 by 40 matrix with ten departures. Two other workloads saw
less than 1% change. These measurements depend on the input mix.

### Reuse street times across independent transit windows

[TransitBatch](docs/advanced.md#reuse-a-transit-query-across-departure-times)
prepares destinations and schedules once. It can reuse up to 1 MiB of
origin access data within a request. Preserved unlinked origins and
all over-budget rows. Removed a copy of the opportunity columns.
Reproduced a lost morning service when a reused frequency filter first
visited an empty evening window. Each window now selects from the full
day. All 219 Rust tests and the demo passed, including repeated windows,
fares, modes, cancellation and comparisons with the original kernel.

Compared release builds against a6e7ddf in six alternating process
pairs per case, macOS arm64, Rust 1.97.1, seed 1729. Ten samples on
three urban graphs (200², 40² and 32² cells per window) used 50.8%,
5.6% and 28.1% less median process CPU with one worker, including
graph load. With four workers and eight chunks the 200² case took
171 ms instead of 808 ms after load. One-departure controls changed
little. Median peak RSS moved by less than 1 MiB in every case, up
0.13 MiB on the small repeated fixture. All eight workloads produced
byte-identical results across 96 processes.

### Fill analytical result rows in place

[Row workers](crates/kernel/src/rows.rs) now write into
one result allocation, including accessibility. Checked empty axes,
overflow, output order, concurrent errors and cancellation. All 213
Rust tests and demo passed.

Compared release builds against 95aaea1 in eight alternating process
pairs on macOS arm64 with Rust 1.97.1. On the synthetic transfer
network, 256 × 256 cells at four percentiles used 7.01 MiB median peak
RSS with one thread, down from 9.01 MiB. Four threads used 7.24 MiB,
down from 9.20. With 16 opportunity columns and eight cutoffs on 32
destinations, the peak fell from 7.19 to 6.17 MiB. Two city samples
had smaller rows and similar memory peaks. All response bytes matched.
CPU differences were small and changed sign across tests.

### Convert clocks on the graph's time zone

[Clock conversions](docs/protocol.md#convert-a-service-clock), realtime
predictions and adjacent timetables now use the same local-noon origin.
A batch accepts up to 4,096 service seconds, civil labels, offset
timestamps or Unix seconds without expanding the timetable. Skipped
and repeated civil labels require the caller to choose a valid instant.

Compared 12,248 values in five IANA zones with Python's
[zoneinfo](scripts/compare_clocks.py), including half-hour transitions
and a 45-minute offset. Added the comparison to CI. Verified the 211
Rust tests, CLI examples, documentation, demo, isolated packages on
Python 3.11, 3.13 and 3.14, static checks and local HTTP. The graph
still has one time zone. Conversion does not imply active service.

### Time fixed stairways in detailed walks

The [walking policy](docs/stations.md#allow-more-time-for-stairs) can
multiply elapsed time on part or all of an OSM flight. Tested transfer
replay, step-free routing, published station times, arrival deadlines
and format 7 round trips. Reproduced a one-second decrease at 1.13
km/h in the first version. The corrected calculation kept times
nondecreasing across 3,528 synthetic sweeps in both walking models.

The [OTP comparison](docs/accuracy.md#explain-the-five-journeys-found-by-just-one-planner)
checks five unmatched requests and isolates the difference between
changing time and changing preference. The default reproduced both
72-request panels used in the stair experiment. Tripling stair time
improved eight of 61 matched endpoints with estimates, worsened two
and increased the count of gaps above five minutes. Verified all
206 Rust tests, fixture builds, the CLI examples, Python package and
loopback checks. The option cannot recover missing OSM tags.

### Reduce the cost of projecting origins and destinations

The [street index](ARCHITECTURE.md#street-projections) no longer
sorts every candidate before checking it. It probes nearby cells and
skips segments only if a latitude bound rules them out. Tested the
strict radii, duplicates, reversed candidate order and 2,196 comparisons
with an exhaustive scan. The 198 Rust tests and the demo passed.

Repeated 4,096 synthetic points per mode on each of three networks
using five alternating release process pairs against d9ce408. On
macOS arm64 with Rust 1.97.1, the median wall time for walking,
cycling and driving projections together fell from 382 to 103 ms,
247 to 85 ms and 259 to 100 ms. This includes the stream round trip
and excludes graph loading. All 36,864 projections and 221,892
separately measured matrix cells matched byte for byte. Peak RSS
was similar. Benefits varied by street density and query type.

### Read large street tables in blocks

The [file reader](crates/kernel/src/saved/columns.rs) fills street
columns in blocks of up to 256 KiB. Transit shapes borrow their
source columns while decoding. Reproduced an underflow on a short
payload followed by a plausible section header. Tested interrupted
reads, changes in file length, invalid sizes and padding, exact block
boundaries and byte round trips. All 196 Rust tests and the demo
passed. Compared 27 graph builds and six rejected inputs across
three profiles with a1f580f.

On macOS arm64 with 24 GiB and ten logical CPUs, Rust 1.97.1 release,
ran seven alternating process pairs per graph. For a graph inventory
request on 50, 168 and 216 MiB files, median maximum RSS fell from
156 to 82, 495 to 307 and 652 to 338 MiB, respectively. Median process
CPU went from 31 to 25, 115 to 99 and 131 to 104 ms. Four further
alternating pairs with eight matrices on each network returned the
same 221,892 cells including nulls. Those panels used synthetic
queries on projected and published timetables. Peak RSS includes
the allocator and depends on the platform and section sizes.

### Interrupt transfer setup without blocking readers

Reproduced a blocked worker when a client disconnected during a
walking speed change. The [cache](crates/kernel/src/transit/speed.rs)
allows one computation per graph and serves completed rows during
replacement. Tested concurrent misses, an already cancelled reader,
an independent deadline and an interrupted partial table. All 189
Rust tests and the demo passed.

In three loopback trials each, a single worker recovered within 9 ms
of disconnect or 2 ms of a one-second deadline. Previously the same
panel took over one second after disconnect. With three clients, the
median response at a cached speed during a different speed calculation
went from 2,373 ms to 6.6 ms. Results matched the CLI. This test on one
station network used synthetic points and does not guarantee latency.

### Reduce the cost of changing walking speed in stations

Reused the physical search result and two length labels in the
[station search](ARCHITECTURE.md#stations-with-fixed-traversal-times).
Replaced vertex-sized stop lookups in transfer and last-mile work.
Compared 1,200 searches with an independent finite-distance oracle,
27 synthetic graph files byte for byte and six shared rejections.
All 185 Rust tests and the demo passed.

Compared release builds against bb1f30b on macOS arm64 with ten
logical CPUs and 24 GiB. Four alternating pairs per network ran
eight matrices in fresh processes. Queries used up to two threads,
seed 1729 and three walking speeds. Across three networks, each set
of 221,892 cells produced identical response bytes. On the station
network the median 4.4 km/h request fell from 3.24 s to 1.30 s.
Median total process CPU fell from 6.81 s to 2.89 s. Peak RSS stayed
near 674 MiB. The two other networks showed little change. Input
snapshots are private. These are synthetic queries on one shared host.

### Restrict transit by feed and line

Applied [route filters](docs/protocol.md#select-transit-routes) before
search in detailed journeys and sampled analyses. The two RAPTOR
implementations use the same eligibility rules. Tested a later branch,
staying on board, overnight trips, cancellations, draws, invalid filters
and concurrent feeds sharing IDs. Verified the CLI, HTTP and the installed
Python package on 3.11, 3.13 and 3.14. All 182 tests and the demo passed.
Line coverage was 94.03% in the library, 84.25% in adapters and 75.38%
in the kernel. On one projected calendar, keeping each selected set of
lines preserved all 62 endpoints. Removing the selected lines gave 58
alternatives and four misses. Route selection cannot pin a vehicle.

### Separate transfer feasibility from route selection

Replayed all walks in both sets of 61 matched journeys and checked
the [eight largest endpoint differences](docs/accuracy.md#explain-the-eight-gaps-above-five-minutes).
Repeated the 72 OTP queries with the original filters and controlled
walking costs. One different candidate explained 1,080 seconds of
a 1,103-second gap. Applying the same cost to every request worsened
16 endpoints. Checked documentation, links and the demo. No change
to routing defaults. The single network has a projected calendar.

### Inspect departures, arrivals and headway periods

Added [stop boards](docs/protocol.md#check-departures-and-arrivals)
across Rust, Python, the command line and HTTP. Reused the per-stop
pattern index and individual call evidence. Tested loops, skipped calls,
GTFS Realtime, eligibility, time changes, dates and a three-row limit
over 172,800 synthetic departures. The count uses interval arithmetic.
Regenerated 49 fixtures. All 176 tests and the demo passed. Checked
Python types and installed builds on 3.11, 3.13 and 3.14 plus loopback
HTTP. All 236 reference vehicle clocks, 226 local clocks with estimates
and 218 strict clocks matched the returned board entries. This was
one projected calendar, without observed passenger trips.

### Anchor frequency templates at the first departure

Reproduced a two-minute shift on exact and non-exact frequency
service when a vehicle waited two minutes at the first stop. Corrected
the offset for [GTFS frequency periods](https://gtfs.org/documentation/schedule/reference/#frequenciestxt).
A negative first arrival offset is valid when checking adjacent
dates. Earlier format-7 graphs are normalized on read. Added tests
for fixed departure and deadline boundaries, strict rejection of
headways, sampled results against a no-dwell control, old graph
loading and invalid offsets. Regenerated all 48 street and timetable
fixtures byte for byte. All 167 tests and the demo passed.

### Record both outcomes of the street intervention

Added the measured connector clock and both the departure and
deadline results to the accuracy guide. Updated provenance for the
projection calculation. The manual's local links passed the check.

### Expose connector timing and isolate a street detour

Kept the router's fixed-point distance to report standalone connector
milliseconds on both timed projections, including trips with omitted
geometry. Verified walk, bicycle and drive at three walking speeds.
All 164 tests and the demo passed. Verified typing, Python 3.11, 3.13
and 3.14 installs and loopback HTTP. All 648 summarized route results
were unchanged. A [one-tag experiment](docs/accuracy.md#separate-the-last-street-from-the-last-connector)
isolated a 388-second street detour. The construction tag and unverified
connector both require independent field evidence. No change to graph
format, link permissions or default timing.

### Inspect walking time to and from platforms

Added [stop access](docs/protocol.md#walk-to-or-from-stops) in Rust,
Python, the CLI and HTTP. Moved the existing endpoint searches into
one module shared by journeys and inspection. Count every matching
platform before limiting metadata. Tested gate directions, walking
boundaries, scoped IDs, declarations, truncation and cancellation.
All 163 tests and the demo passed. Checked Python types, installed
the package on Python 3.11, 3.13 and 3.14 and queried a loopback
server. The 72-request comparison across nine policies was unchanged.
All 124 walks to or from the first and last stops agreed with their
itineraries. Station access alone does not determine service eligibility.

### Build car landmarks one column at a time

Reused one full-width distance vector and radix queue. Chose
landmarks before saturating their times for storage. Tested the old
and new implementation against independent all-pairs distances,
including one-way streets, unreachable pairs, unsigned times above
the signed range, zero costs and small components. All 156 tests
and the demo passed. No saved graph change. Across three alternating
runs in each of two regions, four modes produced byte-identical
responses for 1,024 cells and 64 routes per region. Peak process RSS
fell from 225 to 199 MiB and from 606 to 563 MiB on the mixed tests.
These include first-use preparation and do not measure warm routing
alone.

### Reuse short transfer paths within one itinerary search

Saved up to eight directed traces of at most 256 edges while validating
transfers. Geometry, indoor steps and the timetable duration are
unchanged. Longer paths and detailed OSM link requests use replay.
Verified the bounds and direction in a new unit test, all 154 tests and
the demo. Against 8a10945, full responses matched on 216 queries, two
mixed street and transit workloads and 7,680 warm HTTP calls. On the
last workload the combined changes to street labels and transfer
replay reduced four-client median p95 from 20.51 to 18.25 ms across
five paired runs. These are local results on one network.

### Allocate alternatives only where needed

A street edge now stores the one surviving label inline. Competing
labels use a separate list and retain insertion order. Added tests
against a brute-force Pareto frontier and checked that a single
state on each of 4,096 edges allocates no such lists. All 153 tests
and the demo passed. A first design used a second map and raised
tail latency on one transfer. Replaced that map with indexed lists.
The 7,680 warm responses in a five-pair, one- and four-client retest
were byte-identical. Median CPU fell slightly and p95 remained
about 0.22 ms higher on this workload.

### Separate egress validation from drawing

Kept the split and predecessor checks in a single traversal. Search
can now validate a stop without materializing geometry for every
candidate. The selected trip still draws the same line. Added tests
for valid and unrelated splits. All 151 workspace tests passed. Full
bytes matched on 216 mixed route requests and 3,456 loopback requests
across three graphs. The timing differences were small and mixed.

### Size the reverse stop lookup by transit stops

The stop search stores the span of linked vertices with a sparse
fallback for widely separated IDs. Verified empty, reordered,
unlinked, sparse and excluded stops. All 150 workspace tests and
the demo passed. On three existing format 7 networks, 3,456 warm
loopback requests across both implementations matched their
CLI reference byte for byte. Median four-client peak RSS decreased
on all three. Single-client CPU moved in both directions. The
private workload is not a production benchmark.

### Preserve feasible trips at walking limits and in dense networks

Reproduced three false misses. The stop search cut off the last
second of access and egress, transfer search and its reverse bounds
excluded the exact distance limit, and 200 nearer platforms could
hide a useful departure. Corrected all three. Verified 59, 60 and
61 seconds in both directions, transfers one millimetre either side
of the limit, and 201 closer platforms without morning service at
both ends. Regenerated 46 fixtures byte for byte. All 149 workspace
tests, documentation checks and demo passed. The two static OTP
panels kept their coverage and timing medians. A dense walking
catchment can require more work.

## 2026-12-27

### Verify server answers with concurrent clients

Added a repeatable [loopback comparison](docs/measurements.md#compare-one-client-with-four).
With the generated transfer and deadline cases, 40 warm requests
matched their serial responses at each of one and four clients.
Tested mismatched inputs and responses and rejected a malformed
request. The tool records request percentiles and process CPU and
peak memory. CI checks the answers without enforcing timings on
shared runners. Ran Ruff, strict mypy and the documentation checks.

### Cancel work when a client leaves or a search expires

Added shared cancellation tokens to the Rust query methods, HTTP
stream lifetimes and routing loops. The optional query timer starts
after decoding. Polling is cooperative, so index setup, geometry
and blocked writes can outlive it. Verified token sharing, expired
queries, row and score interruption, early response drops, worker
recovery and flag bounds. Also exercised three early TCP closes and
three one-second expirations on a 1,024-cell workload with a single
loopback worker. Every follow-up route matched the CLI. This is a
recovery check, not a latency guarantee.

### One adjacency index for forward and reverse streets

Derive incoming edge IDs from a single ordered row, including loops
and temporary endpoint changes. Reuse build storage after splitting
streets. The [layout](ARCHITECTURE.md#street-directions) removes one
32-bit edge vector and one offset per vertex plus a sentinel. Saved
graphs are compatible.

All 142 Rust checks passed. Synthetic tests build an independent index
in each direction before and after splits. Three paired passes on two
city networks returned byte-identical output on 2,048 cells and 128
detailed requests across four modes. Five paired graph loads per
network on three extracts produced the same inventories. Observed peak
RSS fell on all three. Timing and allocator effects depend on the host.

### Frequency search within a deadline

Use the timetable's monotonicity checks to exclude late frequency
boardings. End a sorted scan once the next boarding cannot beat the
current best arrival. Keep all vehicles required by transfer selectors,
and use the full scan for unverifiable offsets. Skip non-exact periods
when strict searches cannot use them. Reuse the candidate vector
within a worker.

Compared the selected vehicle, boarding second, estimated flag, rides,
walking time and duration against the full scan for 3,360 cases on a
mixed-frequency fixture. All 141 Rust checks passed. The same 256
projected urban cells matched both the individual routes and three
earlier implementations, including strict misses.

### Tighter arrival probes

Use the seconds left until the actual deadline as an inclusive bound on
arrival. Keep the existing strict cutoff for intermediate stops. Compare
against post-filtering the unpruned full frontier at eight horizons on
three synthetic graphs. Reproduced a dropped zero-duration ride on the
last second when half a one-second headway rounded to zero. Retain the
threshold itself for expected departures. All 140 Rust tests passed,
including the new boundary regression. A separate 256-cell urban
workload matched the earlier full-budget search on every output field.

### Reproduce matrix and route comparisons

Added [a comparison workload and a standalone verifier](docs/measurements.md#compare-journey-matrices-with-single-trips).
It checks the axis order, terminal records and complete normalized rows
from two fresh processes per repeat. Reports timing and status counts
without printing request contents. Added the comparison to CI and
included both measurement scripts in formatting and type checks.

Replayed the synthetic transfer graph locally. Two requests produced
nine rows, 12 journeys and six missing cells. All 18 cells matched in
three passes. Checked the ordinary workload replay, Ruff and strict
mypy. No timing threshold is applied to shared runners.

### Limit transfer history to affected stops

Build a per-stop mask from GTFS transfer selectors, including parent
stations. Only compare previous stops on walks that can carry a
restriction. Check route-wide cutoffs once per boarding label, retaining
vehicle-specific checks. The index is derived and is absent from saved
files. [Transfer rules](docs/protocol.md#calendars-and-transfer-rules)
and their precedence are unchanged.

Compared every stop pair on five synthetic networks with a conservative
search retaining incoming stop identities and checking every departure
individually. Tested both event policies, three transfer margins and five
departure clocks. All 139 Rust checks passed, including reloaded and
multi-feed graphs.

### Work shared across a journey matrix

Keep bounded origin stop times and a single destination's bounds per
worker. Drop them with the current batch. Explain only the empty
strict cells using a second view of the same indices and exact transfer
times. [Memory limits and cache scope](ARCHITECTURE.md#where-resources-go)
apply independently to each worker. The public Engine, stream, Python
and table contracts are unchanged.

Compared 256 cells to single-journey searches on a projected timetable.
All clocks, walking, boardings, estimate flags and misses agreed in
three passes. Tested cache bypass at both bounds, request ordering,
duplicate points, concurrent policies, new batches and reloads. All 137
Rust checks passed. Resource gains depend on repeated endpoints and
the share of cells requiring a second search.

### Matrices of individual journey times

Added [journey matrices](docs/protocol.md#journey-matrix) in Rust,
Python, the stream and HTTP. Reuse street searches and lower bounds
across a pair's clocks. Report arrival, departure, walking, boardings
and provenance from the selected labels. Guard the full request and
each output chunk. Preserve estimated-only and unreachable cells in
[typed and text tables](docs/export.md#journey-times). The sampled
matrix retains its own clock and transfer model.

Compared cells to complete itineraries for deadlines, adjacent dates,
frequencies, delays, station access, through trips and street modes.
Checked cancellation, repeated clocks, invalid requests and nulls.
All 135 Rust tests and examples passed. The installed package passed
14 checks on each of Python 3.11, 3.13 and 3.14 and the loopback test.
DuckDB matched both table encodings including 12 deadline cells and
1,048,576 sampled cells. Local LLVM line coverage was 93.60% in the
library, 83.36% in adapters and 74.41% in the kernel.

### Bound reverse searches with the passenger budget

Reused the kernel's monotone radix queue and one distance buffer
across the duration, boarding and walking bounds of each journey.
Only nonnegative lower bounds above the full time or boarding budget
can be discarded early. Compared the resulting frontiers with pruning
disabled for all stops on three synthetic networks, including deadlines,
through trips and frequencies.

Alternated three release runs each against 0693e1c with a shared
format 7 graph and one worker on macOS arm64. Each process loaded
the graph and answered 216 route requests. All output bytes matched.
Median CPU was 8.04 s before and 7.66 s after. Elapsed time was 8.57 s
and 7.99 s. Peak RSS stayed near 178 MiB. This local result includes
graph loading and depends on the network and query distribution.

### One boarding across scheduled GTFS trips

Added a feed-scoped index for explicit type 4 and type 5 connections.
The route, deadline, sampled and fare searches preserve the first
boarding and the actual sequence of vehicle clocks across splits
and joins. Dated delays can invalidate a continuation. Journey times
separate waiting on the platform from staying on board. Format 7
stores the declared endpoint pairs. Frequency templates with no
vehicle instance remain unsupported.

Rebuilt all 45 synthetic inputs byte for byte. Ran the workspace
checks, including [linked service tests](tests/linked.rs), feed
validation and [installed client tests](scripts/check_install.py).
The tests cover fares, station restrictions, duplicate IDs across
operators, midnight, delays, cancellations, branching, cycles and
deadline boundaries. Separate checks against the MBTA winter timetable
verified 41 standard and 37 wheelchair through journeys, including
the latest departure and the next second. These are targeted
timetable comparisons. Most journeys included estimates.

### Directed station access and boarding profiles

Compiled GTFS pathways into the pedestrian graph. Preserved signed
stairs, directional signs, parallel choices, reported and inferred
costs, and effective trip and stop declarations. Marked positionless
indoor nodes, kept their paths out of map geometry and removed false
population warnings. A closed vehicle cannot borrow a pattern's pickup
permissions. Rebuild graphs for format 6.

An early station replay counted 92 seconds of steps in a 90-second
transfer. Applied the replayed cost with and without intersection
penalties. Rounded each station step before reducing transfers and
kept horizontal length independent of clock time at every walk speed.
The [239.2 m regression](tests/stations.rs) changes the train in both
the detailed and matrix result. Exercised reload, inconsistent files,
one-way access, unknown lengths, three speeds, fare routing and
physical distance cutoffs in both directions. Recreated 36 ZIP and PBF
fixtures byte for byte. Workspace checks, demo and the two executable
reference guides passed. Verified 12 installed-package checks each
on Python 3.11, 3.13 and 3.14 and loopback HTTP parity.

On a separate public [MBTA feed](https://github.com/mbta/gtfs-documentation/blob/master/reference/gtfs.md)
and [Massachusetts extract](https://download.geofabrik.de/north-america/us/massachusetts/index.html),
preflight now accepts 579 unpositioned junctions. Imported 9,535 declared
pathways. An independent Dijkstra search using the same clock assumptions
matched all 3,616 directed entrance and platform pairs per profile,
including unreachable pairs. Checked 42,114 directed steps. Of 24 seeded
journey requests, 22 returned itineraries in each of two builds
(standard and wheelchair). All 44 deadlines passed forward replay and
the next-second boundary. These tests permit estimated timetable events
and do not certify infrastructure, service quality or equipment status.

### Boarding rules and fare identities

A synthetic stop closed to passengers still allowed fare-constrained
alighting. Applied pickup and drop-off flags in all three multi-criteria
scans. Checked scheduled and headway service in both directions,
including through rides. Matched route keys as pairs, dropped redundant
per-pattern maps and tested duplicate rules, one-name GTFS routes,
colon-bearing IDs, null names and literal text in a fare archive.
Identical agency and route pairs across feeds share one fare policy.

### Adjacent service-day routing

- Combined dated vehicles only on request, preserving the original graph
  and GTFS IDs. Anchored service days at local noon minus 12 hours.
  Tested year boundaries, New York's 23- and 25-hour transitions,
  cancellation on the second date and an empty anchor calendar.
- One comparison exposed five changed cells out of 72 because an inactive
  frequency template consumed an extra random draw. Reused the original
  slot and kept simultaneous dated instances independent. Matched 56
  synthetic forward and deadline checks, 288 matrix values across two
  seeds and all contours against equivalent single-date schedules.
- Ran workspace checks, example, Python static checks, the 11 installed
  checks on Python 3.11, 3.13 and 3.14 and loopback HTTP. The cached
  calendar window shares streets and physical transfers. It may add
  timetable memory and cannot mix time zones.

### Routing engine comparison

- Compared journey planning, network analysis and interfaces across
  [seven engines](README.md#how-viafold-compares). Checked project
  documentation, including the OTP 2 analysis guidance, the MOTIS API
  and Valhalla bindings. Removed packaging and file-format details
  from the table. Checked local links and executable protocol examples.
  The comparison makes no performance or interoperability claim.

### Atomic GTFS Realtime schedules

- Applied dated changes to a shared network. Original stop sequences
  disambiguate loops. Split service exceptions preserve other dates.
  Isolated changed trips handle overtaking. A failing test reproduced
  a 45-second error from interpolating across a predicted event.
- Adapted selected protobuf readers. Added bounded decoding, freshness,
  translated alerts and complete replacement from operator files.
  SHA-256 identities preserve warm views on unchanged inputs. Request
  readers pin one revision while a new batch is validated off-lock.
- Rebuilt synthetic protobufs with official bindings. Ran the workspace,
  demo, examples, Python checks, local package installation on Python
  3.11, 3.13 and 3.14 and loopback reload. Native line coverage reached
  92.74% library, 83.03% adapters and 71.76% kernel. See the
  [operator guide](docs/realtime.md) for accepted messages and limits.
  Verification used synthetic feeds. No provider uptime or live
  prediction accuracy was measured.

### Repeated stops and original GTFS sequences

Reproduced missing stop sequence data on an out-of-order loop that
calls twice at the same stop. Store ordinary 1-based runs implicitly and
intern other sequences per feed. Saved format 5 checks monotonicity,
length and references. Verified the loop, two feeds, reload, scenario
round trips, the full workspace checks and demo.

### Engine comparison and journey evidence

Updated the README with the approved logo and a comparison against the
upstream projects' published interfaces. The [accuracy study](docs/accuracy.md)
describes the private 72-query experiment, including coverage, timing
outliers and the cost of excluding inferred events. Primary and secondary
median absolute endpoint gaps fell from 335 to 33.5 and 279 to 30 seconds
on 22 and 39 common requests when estimates and the explicit timing policy
were enabled. These historical measurements concern a single network.
Manually reviewed the time–stop plot, checked it against the GTFS calls
and verified the examples, demo, links, Ruff and mypy. No input data,
personal locations or decorative illustrations are included.

### Per-component coverage and export isolation

Measured native lines with the pinned LLVM tools on macOS arm64.
The public layer reached 94.12%, adapters 83.38% and the kernel 71.41%.
CI now requires at least 90%, 75% and 70% respectively. The instrumented
workspace passed, including disabled exports, filename containment,
collisions and recovery. Clippy, Ruff, mypy and manual links passed.
[Counting rules and exclusions](CONTRIBUTING.md#native-coverage) include
in-module tests and exclude separate integration test sources.

### Native Parquet and CSV exports

Added explicit local file output for analytical requests, including
permitted stream directories, exclusive publication and native Python
exports. HTTP cannot invoke it. A 16,384-record group reduced median peak
RSS from 10.39 to 7.36 MiB relative to 65,536 on the synthetic grid.
[Five alternating pairs](docs/export.md#reproduce-the-comparison) gave
665,602 versus 37,769,965 bytes and 73.43 versus 122.10 ms CPU (Parquet
versus CSV). CSV peak was 4.63 MiB. DuckDB verified all 1,048,576 cells,
nulls and the small score table. Checked workspace, no-default build,
links, CLI, exclusive writes, three installed Python versions, types,
loopback HTTP and the independent reader on the installed wheel.
Resource figures are illustrative and include process launch and sync.

### Terrain and projected raster checks

Added synthetic GeoTIFFs in geographic and projected coordinates. Verified
strip truncation, invalid georeferencing, PackBits, asymmetric costs on
foot and by bicycle, unchanged driving costs, hierarchy equivalence and
reloading. The fixture uses 8 km/h cycling to expose differences after
minute rounding. Targeted Clippy and both native integration tests passed.

### Inspect a schedule before building

Added a single-feed GTFS check to Rust, Python and the CLI. Keep
complete counts and return a bounded sample without input paths, IDs
or field values. Verified an unreadable input, six small schedules and a
generated 140-issue file with a cap of 64. Workspace checks, demo,
Ruff, mypy, wheel tests on three Python versions and HTTP passed.
Cross-feed and graph rules still require a build.

### CSV export integrity

Reproduced acceptance of duplicate output names and audited the writers
for mismatched counts. Check names and dimensions before entering worker
threads, validate percentile columns and keep destination counts with
expanded matrices. Verified CSV quoting, WKT, route IDs, minutes, sparse
rows, chunks and errors in the new integration suite. Workspace checks,
documentation links and the demo passed. Existing files can still be
replaced, so each export needs its own directory.

### Street routing differential tests

Compared every cell of a 47 × 47 table (including duplicates and a
disconnected point) for the full, hierarchy and automatic modes. Covered
both directions, walking and cycling speed changes, car travel, cache
eviction, cold load, cancellation and polygon priority. The two integration
tests and instrumented Rust suite passed on the synthetic grid.

### Extended GTFS service clocks

Reproduced rejection of a Friday trip ending after midnight. An explicit
`extended_hours` flag now keeps query bounds, visit windows, matrix samples
and deadline refinement on the selected calendar through 47:59:59. Checked
the exact 24:30:01 arrival, adjacent seconds, date exceptions, default
rejection, all workspace checks, demo, Python 3.11/3.13/3.14 wheels and
loopback HTTP. This does not merge service from two different dates.

### Repeated frequency templates

Added a dense synthetic fixture and a bounded time-only optimization for
identical call arrays. Compared all stops and draws against independent
entry scans at twelve start times and five seeds. Replayed all cells
against the pinned upstream, including nulls, reload and multiple threads.
Rejected a sorted-departure experiment after a two-pair CPU regression.
The retained version calculates the first feasible base algebraically.

In five alternating release pairs against 3817e27 on local projected
networks, median CPU fell from 3.18 to 1.69 s for the frequency-heavy
workload. The other moved from 1.24 to 1.21 s. Median peaks were
524 to 526 MiB and 180 to 180 MiB. All normalized results matched.
macOS arm64, ten logical CPUs, two matrix threads and a shared host.
Workspace checks and the synthetic demo passed. These comparisons
measure this optimization alone.

### On-demand walk access

Removed the per-query graph of walking times and per-edge search state
from pedestrian access in transit analysis. The common two-label walk
now supports separate distance and second costs. Retained integer partial
edges, same-edge direct times, directional slope and connector state.
Compared every vertex and direct result with a full edge search across
four speeds and four horizons, including a directed synthetic slope
fixture. Workspace checks passed. Two alternating release pairs on each
of two local networks preserved all normalized outputs. These were
point workloads. Vehicle access keeps the original search.

### Combined walking egress searches

Seeded one reverse search with the exact along-edge costs of both
projections when the total walking budget cannot exceed the independent
2 km cutoff. Larger budgets retain two separate searches. Compared
directed and zero-cost fixtures against independent edge relaxation
at different offsets and radii, including 2 km plus one millimeter.
Workspace checks, demo and two alternating release pairs on each of
two local networks passed without matrix or normalized trip changes.
Projected offsets can identify a street position in memory. See
[the cache design](ARCHITECTURE.md) and [operating limits](SECURITY.md).

### Advanced Rust analysis

[Public Rust scenarios](tests/native.rs) exercise isolated service changes,
new stops, scheduled and headway routes, derived graph reloads, fares,
discounts, archive handling, service calendars and minute-grid arrival
queries. Added [analysis semantics](docs/advanced.md) with coordinate
order and sampling differences. Workspace checks and demo passed.
Synthetic prices do not establish local tariff correctness.

### Installable client and verified builds

Added a platform wheel containing a typed Python client and native
executable. The installer preserves notices and the dependency inventory,
remaps local paths, and checks wheel entries and hashes. The client
streams results from one process and checks completion, framing and
concurrent use. Added [installation](docs/installation.md), [Python](docs/python.md)
and runnable examples. CI builds the wheel and exercises clean environments.
Only manually requested builds on private main can retain wheel artifacts.

Verified on macOS arm64 with Cargo installation into a fresh root,
isolated uv tool and project installs, Python 3.11, 3.13 and 3.14,
all protocol examples, loopback HTTP from the installed wheel and
Rust/Python example agreement. Ruff, strict mypy, workspace checks
and the demo passed. No public registry or Windows build was tested.

### Optional local HTTP interface

Moved the CLI to src/bin/viafold and shared request parsing, dispatch and
NDJSON framing with a loopback-only server. One loaded graph serves a
bounded pool. Blocking workers send bounded chunks outside the I/O loop.
Added help and version commands. See [HTTP](docs/http.md) for admission
and cancellation behavior. Ran all checks, the demo, a build check
without HTTP and real loopback tests on macOS. In-process tests include
paused time, bad requests, capacity, disconnects and large replies.
The service has no authentication and is for trusted clients only.

### Atomic graph creation

Added Engine::save_new and switched the CLI to publish a synced temporary
file with an exclusive same-directory hard link. The initial existence
check alone could race. Four simultaneous writers now leave exactly
one complete graph that reloads. The replacement API is still explicit.
Workspace checks, documentation and the mixed example passed. The new
path requires hard-link support in the output directory.

### Check operator clocks and transfer eligibility

New independent networks reproduced an invalid mixed clock, an illegal
trip-to-trip change and a missed minimum of one second. Preserve a later
incoming trip when change permissions differ. Handle platform ancestry,
scoped IDs, calendar additions and removals, service with only exceptions,
exact headway ends and Unicode labels, including save and reload. Strip
local directories from saved feed names. Workspace checks, manual examples
and demo passed. Analysis still uses reference transfer semantics.

### Make the engineering contract executable

Expanded AGENTS.md with area-specific checks and change, evidence and
delivery rules. Exercise every operation in the protocol manual on a
single synthetic graph and validate local links and diagram metadata.
The full checks and demo passed locally. The previous revision passed
the [Linux run](https://github.com/ToniFdezG/viafold/actions/runs/52158407187).

### Check ordered visits and their time windows

Join independently validated journeys in either direction. A fixed start
window and a 228-second stay just fit the synthetic transfer. One more
second fails. Test asymmetric boundary allowances, order, a full forward
and backward replay, and invalid input. Workspace checks and demo passed.

### Separate direct walking and stop access limits

A walk longer than the stop-access budget failed despite an explicit
direct allowance. Pass the correct inclusive cap to street search and
check the final leg after adding both endpoint gaps. Test a boundary
second in each direction and keep the tighter transit access constraint.
The full checks and CLI demo passed.

### Bound surface propagation after timetable search

Remove the complete stop-to-grid walking table. Share a directed two-state
search between transfer compilation and point and grid egress. Tests
compare full and tiled outputs, cancellation, all fixture cells and the
per-edge reference. The full checks and CLI demo passed.

### Export cumulative travel-time contours

Trace Web Mercator surfaces into GeoJSON with explicit winding and
hole preservation. A street fixture exposed zero-area backtracking on
a cutoff plateau. Remove these exact retracings and report their count.
Check every cell on synthetic scheduled and headway networks against
the pinned reference. The full checks and CLI demo passed.

### Accumulate weighted opportunities in the router

Expose all five decay functions through the same query validation and
stream completion rules as matrices. A synthetic two-ride journey ends a
second after a cutoff. Tests cover strict thresholds, missing destinations,
several attributes, percentile order, sink cancellation and invalid decay
parameters. Workspace checks and demo passed.

### Report departure-window percentiles

Added bounded, seeded sampling, with one result row per percentile.
The default still uses one draw per instant. On the synthetic scheduled
and frequency feeds, change chunk size and worker count and compare all
rows including nulls. The full checks and CLI demo passed.

### Accumulate walking time across intersections

A ten-edge straight walk took 1,120 s for about 1,112 m at 1 m/s.
Keep the unused fraction of a second in detailed search labels and
count both endpoint gaps before rounding. Check the return boundary
and signals separately, and remove the 200-stop cutoff in this mode.
The workspace checks and CLI demo passed. Matrix timing is unchanged.

### Street modes and alternatives

Added bike, car and walk queries on street-only graphs, transit mode
filters, explicit projection gaps and a maximum connector limit. Compare
journeys on time, transfers and walking at one-second resolution. Verify
calendar independence, reverse replay, strict validation, omitted points,
rejected matrix rows and columns, and the Pareto frontier on the grid.

### Distinguish pedestrian signals and station evidence

A two-signal fixture exposed two errors. The search charged a vehicle
signal to walkers and counted a phantom turn where projection placed
the destination one coordinate unit away from a vertex. Verify straight
walks at both signals and on the turn-aware transfer. Store the pedestrian
signal flag and optional metro OSM matches in graph format 3. Check missing,
ambiguous, distant, disabled and reloaded boarding associations.

### Graph and vehicle inspection

Inspect a running trip on a service date, including its endpoint flags
and clock model. Distinguish frequency offsets from scheduled seconds
and reject unknown feed scopes. Tests cover a valid weekday, a service
gap, public names, the two interpolation rules and frequency windows.

### Detailed pedestrian intersections

Added opt-in street turn and signal delays. Replay transfer walks on
the actual street graph and rerun timetable labels until no selected
transfer is optimistic. A generated signal and a short connection show
a missed vehicle, the later replacement and the rejected earlier deadline.
Check both directions and preserve all original matrix regressions.

### Reuse a single bounded schedule index

Detailed option searches no longer materialize a second set of RAPTOR
clocks. Recheck FIFO on the selected time model, including vehicles with
different source evidence. Keep one dated pattern and lower-bound index
per graph, capped at 16 MiB of payload. A different timetable receives a
new cache. Compare cold and warm outputs across dates, strictness, modes,
station settings, walk budgets and overlapping queries. Workspace checks,
Rust documentation and the mixed stream demo passed.

### Source clocks and station traversal

Reproduced a faster journey wrongly labelled as scheduled when a boarding
clock was missing. Preserve source evidence and the selected trip through
search, reconstruction and graph reload. Apply boarding rules while
searching so a later valid ride can still win. Add passenger labels,
a per-hop interpolation option, independent access and transfer margins
and a metro connection allowance. Decode schedule columns directly from
the saved section. Graph format 2 requires rebuilding older snapshots.
Verified the generated three-trip feed, exact boundaries, strict fallback,
reload and both time directions with the workspace checks and demo.

### Reuse work across seconds, origins and draws

Reuse street access, egress and lower bounds for arrival probes. Compare
against exhaustive forward seconds on the transfer fixture. Cap reverse
walk search with a conservatively rounded radius. Replace per-template
allocations with a shared headway index and keep RNG order for early,
late, short and inactive periods. Verify multi-percentile rows and
all workspace checks, Rust examples and the mixed stream demo.
A cold destination set still incurs graph traversal before reuse.

### Exact, bounded last-mile routing

Adapted the selected kernel modules and introduced a distinct Viafold
graph format. Build transfer lists one stop at a time and reconstruct
last-mile distances from incoming edges on demand. Share a bounded
cache across queries. Run a single worker inline. The reference stays
a test-only dependency. The old-format size regression failed before
the change. Check reverse distances against forward traversal at every
synthetic vertex, including asymmetric edges, link restrictions and
zero-length edges. Compare scheduled and headway matrices across seeds,
speeds, percentiles and graph reloads. Run the workspace checks and demo.

### Focused source selection

Removed both full upstream trees. Pinned the reference kernel by version and
checksum, adapted the journey model and distance calculation and replaced
the full reference engine in tests with a tiny exhaustive timetable
witness. Preserved attribution. Replaced the city
sample with deterministic scheduled and frequency fixtures. The 14 tests,
fixture regeneration, formatting, Clippy, API docs and demo passed locally.

### Initial private prototype

Tested two pinned upstream revisions. Added a Rust library and NDJSON program with a shared
network, typed journeys and geodesic calculations. A separate
connection scan checked the two-ride timetable independently in tests.

Verified independent departure sampling, chunk order, frequency opt-in,
one-second boarding and arrival boundaries, atomic graph reload, transfer
clocks, corrupt input and stream recovery. The synthetic access walk
exposed an extra full street edge. The adapter now clips at the street
snap or omits inconsistent geometry and preserves the journey clock.

Local Rust 1.97.1 checks passed 14 tests on macOS arm64. Linux CI
also passed. [Two repeated fixture workloads](docs/measurements.md)
produced stable output digests. Cross-day detail, real-time data, full
application replay and production parity remain open.
