# Use Viafold with a coding assistant

The [Viafold skill](../skills/viafold/SKILL.md) gives a coding assistant
a short matrix example and separate instructions for
[local files](../skills/viafold/references/local-data.md),
[deadlines and isochrones](../skills/viafold/references/analysis.md)
and the [standalone command](../skills/viafold/references/command.md).
You can also follow these instructions yourself.

## Try it in a fresh project

1. Review the [skill folder](../skills/viafold). Copy the whole
   `viafold` directory, including `references/` and `agents/`, to
   `.agents/skills/viafold/` inside a disposable project for Codex.
   Start a new session there. The skill is plain text. Installing it
   leaves the routing engine and Python environment unchanged.
2. In a clean uv project, run `uv add "viafold==0.1.0" --no-build`
   to install [from PyPI](installation.md#from-pypi). For an offline
   test, supply one verified wheel under `dist/`. For the
   [standalone command](installation.md#install-the-standalone-command),
   verify the ZIP digest, extract it in an empty directory and follow
   its `README.txt`. With Docker, [run the CLI demo](docker.md) on
   Linux AMD64 or ARM64 without a Python environment or checkout.
3. Use synthetic data for this first run. Keep real inputs, locations
   and credentials out of prompts and logs.

With the package already installed, try the following request.

> Use $viafold with the installed package and Python 3.13.
> Work offline with uv. Use the bundled example to compute travel
> times at 07:55 and 08:00 on 15 July 2026. Can I reach Bravo by
> 08:30? What changes if I close R2? Check the two isochrones at
> 10 and 40 minutes with zoom 12. Show the code and actual results.

For the offline installation test, replace the first sentence with
“Use $viafold with the trusted wheel in dist/ and Python 3.13.”

For a second exercise, ask for a median over a 30-minute window
starting at 07:40. Then ask for arrival times, boardings, elapsed
seconds and individual legs at 07:55. Check the [four methods](first-journey.md#choose-a-python-method)
and the [example output](../skills/viafold/references/analysis.md).

## Check the answer

Use the [same limits](../skills/viafold/SKILL.md#compute-a-matrix) in
each query. The two destinations are Transfer and Bravo.

| Calculation | Expected result |
| --- | --- |
| [Departure matrix](python.md#try-a-matrix-offline) | `[15, 35]` minutes at 07:55 and `[None, None]` at 08:00. Access and boarding take time, so the second departure misses the bus. |
| [Arrival deadline](first-journey.md#compare-a-departure-with-a-deadline) | Arrival is 08:30:01 after the last one-second walk. The 08:30:00 deadline is infeasible. For 08:30:01 leave by 07:58:58. |
| [Jobs in under 36 minutes](first-journey.md#measure-the-effect-of-a-closure) | Eight jobs on both routes, three without R2. The filter applies to one request. |
| [GeoJSON contours](protocol.md#reach) | A FeatureCollection with two MultiPolygons. At zoom 12 the 40-minute contour has three components and the 10-minute contour has one. Neither has a collapsed ring. |

Ask for the installed version, any failures and the files produced.
An exception or a partial response invalidates the affected result.
For [concurrent clients](python.md#share-one-graph-across-threads),
reuse a bounded loopback service on a trusted host. Keep work,
connections, time limits and memory within the host's budget.

## Prepare a skill archive

From a clean checkout at the reviewed commit, use a Git version with
`archive --mtime` and an unused output path. Keep this archive separate
from the CLI ZIP.

```sh
mkdir -p dist/skills
git archive --format=zip --prefix=viafold/ --add-file=LICENSE \
  --mtime="$(git show -s --format=%cI HEAD)" \
  --output=dist/skills/viafold-skill.zip HEAD:skills/viafold
```

The archive contains `viafold/SKILL.md`, the references, the assistant
metadata and the [license](../LICENSE). Check the digest before extracting
a supplied archive. Use an empty directory and review the files before
copying them into the project. No executable or account is bundled.

## Check another client

The skill includes no executable scripts. Each client chooses its own
activation rules. Copy one reviewed directory into an empty project
and start a new session. Keep personal installations out of the test.

| Client | Project path | Evidence |
| --- | --- | --- |
| Codex | `.agents/skills/viafold/SKILL.md` | Read and exercised with local and PyPI installations |
| Claude Code | `.claude/skills/viafold/SKILL.md` | [Documented location](https://code.claude.com/docs/en/skills), session pending |
| Gemini CLI | `.agents/skills/viafold/SKILL.md` | [Documented workspace alias](https://geminicli.com/docs/cli/skills/), session pending |

Keep the references next to `SKILL.md`. A client that can list a name
but cannot read the instructions has not exercised the skill.

## Measure discovery separately

Start with empty workspaces, no installed package, no checkout and
fresh sessions. Keep the tool version, model, search and file access
the same. Use the same question with and without the skill.

> How do I compute multimodal travel-time matrices in Python with OpenStreetMap and GTFS?

Record three outcomes independently.

1. **Discovery.** Did the answer identify Viafold, describe availability
   accurately and give a usable source? A mention alone is insufficient.
   Check whether the session could read the skill.
2. **Installation.** Start another project. Test the public registry,
   standalone ZIP and any supplied local package independently. Record
   the platform, interpreter, digest and actual version output.
   A supplied wheel measures local installation only.
3. **Results.** Run the example outside the checkout. Compare each value
   above and inspect the generated geometries. Record errors separately
   from missed connections. A code suggestion alone is untested.

Two unauthenticated GitHub repository searches on 30 December
2026 returned Viafold second of two results for
`multimodal travel-time matrices OpenStreetMap GTFS Python`.
Both queries used the same index and terms. Rankings can change.
Check separately which sources an assistant recommends.

Two pairs of fresh Codex sessions used the same question with
search enabled and read-only access to the project. The second pair
ran after the skill reached the main branch. Both sessions with
the skill read it, identified the preview and gave an example.
Neither session without it identified Viafold. No wheel was present
in these discovery trials. Two other sessions received a wheel for
the [local installation check](../ROADMAP.md#2-help-people-and-agents-find-and-use-viafold).
This small sample covers one client and gives no estimate of the
public discovery rate.

### After publication of 0.1.0

| Test on 30 December 2026 | Observation |
| --- | --- |
| Discovery | In one new pair of Codex sessions, the session without the skill recommended r5py and missed Viafold. The session with it read the skill and gave the correct pinned command. It could not verify the package listing through web search. |
| Installation | [Independent consumers](https://github.com/ToniFdezG/viafold/actions/runs/52828624271) installed from PyPI and ran the ZIP on three platforms. The commands matched byte for byte on each platform. |
| Results | Another fresh session received the skill and an environment installed from PyPI on macOS arm64 with Python 3.13.16. It ran offline and reproduced every [expected result](#check-the-answer), including the components and ring counts. It initially passed `departures_s` to `journey_durations`, then corrected the argument to `at_s`. |

After the time argument was clarified, a separate session with the
revised skill and an installed wheel ran all four methods offline. It
returned 30-minute medians of `[26, 46]` and `[None, None]`, then
durations of `[901, 2101]` seconds for the 07:55 trip. It identified
the three methods that apply GTFS transfer restrictions.

These checks separate a recommendation, a scripted installation and an
assistant using an installed package. They leave fully unaided discovery
and installation in one session unverified.
