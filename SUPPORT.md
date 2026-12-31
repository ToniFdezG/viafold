# Get help with Viafold

For setup, start with [installation](docs/installation.md) and the
[offline trip](docs/python.md#try-a-matrix-offline). For a result that
looks wrong, check [units and timing](docs/protocol.md) and the
[known differences](docs/reference-checks.md). Use the
[upgrade guide](docs/upgrading.md) when clients and graphs differ.

## Choose a channel

- **Security or data exposure.** [Report privately](SECURITY.md).
  Keep details out of public issues, comments, CI logs and pull requests.
- **Conduct.** Follow the [reporting guide](CODE_OF_CONDUCT.md#report-a-concern).
- **Usage, bugs or changes.** [Search existing reports](https://github.com/ToniFdezG/viafold/issues)
  and add a small example to a matching issue or
  [open a new one](https://github.com/ToniFdezG/viafold/issues/new/choose).
  This is a public community forum. There is no guaranteed response time.

Never attach private feeds, saved graphs, passenger coordinates,
traces, credentials or full logs. Replace the input with a synthetic
case. If you cannot share the case, describe the structure and report
only aggregate counts. Include the version or commit, operating system,
architecture and interface. For performance reports include the [workload
and measurement method](docs/measurements.md), including answer checks.

## Example report

**Why does one second remove the only connection?** Viafold 0.1.0
from PyPI, Python 3.13, macOS ARM64. I expected the 08:15 bus to
remain available with a five-minute transfer. This is the entire input
using the [bundled synthetic network](examples/first-trip.ipynb).

```python
from viafold import example_network

with example_network() as network:
    for gap in (300, 301):
        trip = network.route(
            date=20260715, at_s=28500,
            origin=(-77.05, 38.900), destination=(-77.03, 38.910),
            limits={"walk_minutes": 5, "trip_minutes": 60, "rides": 2},
            policy={"transfer_slack_s": gap},
        )
        print(gap, None if trip is None else trip["arrival_s"])
```

Observed output

```text
300 30601
301 None
```

The [timetable](docs/computations.md)
explains the boundary. The first bus arrives at 08:10 and the second
leaves at 08:15. A required transfer of 300 seconds fits exactly.
A requirement of 301 seconds misses the bus. The last walk accounts
for the arrival at 08:30:01. This is expected behavior.

## Triage for maintainers

1. Check for sensitive content first. Restrict its spread and follow
   [private reporting](SECURITY.md) for a suspected vulnerability.
2. Look for an existing report. Prioritize data loss, incorrect answers,
   crashes and installation failures. Distinguish an unreachable trip
   from a rejected request or interrupted search.
3. Reproduce with the reported version, then compare the same synthetic
   request on the current branch. For a missed connection check one
   second before, at and after the boundary. For slow queries separate
   graph loading from warm requests and confirm identical answers.
4. Record what you could repeat, what remains unknown and the next
   check. Link any fix, regression test and relevant [release notes](RELEASES.md).
   For expected behavior, point to the documented rule and improve
   the example if needed.
