# Upgrade Viafold and keep a way back

Keep the previous command, Python environment, graph and build inputs
together. Test a new version on a copy before switching traffic.
The [release notes](../RELEASES.md) describe changes in answers
separately from changes to the protocol and graph format.

## Choose a version

The following policy applies to the documented Python API, CLI,
HTTP endpoints and NDJSON stream starting with the next release in
the 0.x series. It covers published versions. A development checkout
can include unfinished changes.

| Change | Patch in the same minor line | New minor line |
| --- | --- | --- |
| Python | Keep documented imports, signatures, return shapes and exception bases. | New methods and optional arguments can be added. Migrate deprecated calls before removal. |
| Command | Keep commands, flags, successful exit codes and machine-readable output. Treat any nonzero exit as a failure. | Check new defaults, limits and failure codes before switching. |
| HTTP | Keep existing endpoints, methods and status meanings. Additional headers are optional. | Check new admission, timeout and selection policies. |
| Stream and HTTP bodies | Keep required fields, types, units, row order and terminal records. | Check new request options, response fields and any documented migrations. |
| Saved graph | Keep reading every format supported by that minor line. | Check the read and write formats separately. Plan a rebuild if the old format is dropped. |

A bug fix can change an answer in either kind of release. Compare
journeys, reachability and cutoffs as well as schema. See the [crossing
vehicles](accuracy.md#a-later-vehicle-arrives-first) for one example.
Exact replay needs the original program, graph, policy, service date,
prediction snapshot and random seed where applicable.

Before removing or renaming a documented interface, keep the old form
through one published minor line with a replacement and a migration
example. For example, an option deprecated in 0.2.0 remains available
through 0.2.x. Its earliest ordinary removal is 0.3.0. Announce the
change in the release notes. If continuing to accept input would put
data or users at risk, document the affected versions, safe alternative
and immediate change in the fix. Explicit experiments, internal Rust
layouts, timings, log text and help formatting are outside this policy.

## Check the files

| Graph | 0.1.0 reader | Development reader | Action |
| --- | --- | --- | --- |
| Format 7 | Yes | Yes | Saving preserves format 7. Rebuild to use finer station distances and lift levels. |
| Format 8 | Yes | Yes | Retain a separate copy for rollback. New builds use this format. |
| Other revision | Unsupported | Unsupported | Use a compatible reader or rebuild from trusted OSM and GTFS inputs. |

A binary version and a saved graph revision are different identifiers.
The [reader tests](../crates/kernel/src/saved/tests/file.rs) exercise
both supported revisions. The cross-version installation test below
uses format 8. Opening a GTFS ZIP as a graph is an input error. See
[diagnostics](installation.md#recover-from-a-failed-request) for the
distinction between a wrong file, an incompatible graph and a failed
read.

## Move a client

1. **Save a baseline.** Keep the old binary digest and package lock.
   Use [the same requests](migration.md) on a copy of the old graph.
   Save expected rows, nulls, estimates, cutoff results and exit status
   outside Git. Keep any credentials and private locations out of logs.
2. **Try the new engine.** Start a separate process. For Python, pass
   the trusted command path as `binary=` to `Network` or `serve`.
   For HTTP, use another loopback port. For the CLI, invoke the full
   path. Keep command directories separate even when filenames match.
3. **Check both directions.** Test the current client with the new
   engine, then the new client with the old engine. Avoid sending new
   fields until the receiving engine supports them. Read [complete
   replies](protocol.md#errors) including the row count. Ignore
   optional response fields you do not use. Older commands can lack
   diagnostic codes. Never infer success from a partial response.
4. **Switch and observe.** Compare [resource use](performance.md)
   with identical workloads. Drain [existing requests](http.md#stop-a-server)
   before retiring a process. A change to a file does not replace
   an already open network.
5. **Roll back if necessary.** Select the prior environment and binary,
   restore their original graph and restart. Replay the baseline before
   resuming traffic. If a rebuilt graph cannot be read, use the saved
   copy instead of editing its header.

The [routing schema](protocol.md#validate-a-routing-request-or-response)
covers seven operations. Test shared examples against both commands.
A reader that only validates individual rows can still accept an
incomplete response. Check the [order and terminal count](protocol.md#check-a-complete-matrix-reply)
before saving results or switching traffic.

## Rehearse a switch

Run the [offline replacement check](installation.md#verify-an-offline-installation)
with two trusted wheels. The checked-out Python examples are used only
with the matching candidate. The [compatibility test](../scripts/check_compatibility.py)
uses the same [three requests](../examples/transfer.ndjson) for both
clients. It covers each pairing below on a graph built by each engine.

| Installed client | Command | Stream | Local HTTP |
| --- | --- | --- | --- |
| 0.1.0 | 0.1.0 | Pass | Pass |
| 0.1.0 | [Development](https://github.com/ToniFdezG/viafold/commit/02b0ab139d35182508d687c730eee83b3c4209f1) | Pass | Pass |
| Development | 0.1.0 | Pass | Pass |
| Development | Development | Pass | Pass |

Measured on macOS ARM64 with CPython 3.13 using the published 0.1.0
files and the local wheel at `02b0ab1`. Each combination rejects a
missing graph and an unknown request field. It then returns the two
matrix rows `[15, 35]` and `[null, null]`, an 08:30:01 arrival and
a latest departure of 07:58:58. The commands agree on all fields
of this example. The check compares graph bytes after each direction
and verifies the installed command after restoring the old wheel.

This is a small integration test. It does not cover every operation,
prediction, regional policy or graph. Repeat it with the requests
and concurrency your deployment needs.
