# Security and privacy

Viafold processes trusted inputs on a local machine. The repository
and its workflow logs are public. [Report a vulnerability privately](https://github.com/ToniFdezG/viafold/security/advisories/new)
with a minimal synthetic reproduction and the affected revision.
Exclude credentials, environment dumps, passenger data and raw request
logs. Keep sensitive details out of issues and pull requests.

## Supported releases and response

The latest stable patch on the current minor line receives security
fixes. The supported line is currently 0.1.x. Move older installs to
the [latest applicable patch](RELEASES.md). Preview builds are for
testing. Check container revisions separately. A patched command
also needs a new, verified image before it reaches container users.

1. The repository maintainers own private intake. A maintainer
   acknowledges the report in the private thread, names a lead and
   records affected versions, platforms, exposure and a minimal safe
   example. Keep unconfirmed details and workarounds there.
2. The lead checks whether the affected code is reachable in the CLI,
   library, server or build. Inspect both the shipped dependency graph
   and development tools. Pause an affected release or workflow while
   investigating. Record any temporary mitigation and who will remove it.
3. The release maintainer verifies the smallest effective fix with
   regression tests, an independent review, [notice checks](docs/releasing.md#review-a-maintenance-change)
   and the [upgrade and rollback tests](docs/upgrading.md#rehearse-a-switch).
   Coordinate disclosure privately. Use a new patch and fresh digests.
   A public pull request or CI log can reveal an unannounced issue.
4. After coordinated disclosure, link the advisory, affected and fixed
   versions, mitigation, recovery steps and verified downloads from the
   release notes. Check the public files and follow up on failed upgrades.

## Check public advisories

The [verification workflow](.github/workflows/ci.yml) runs a
[read-only inventory check](scripts/check_advisories.py) on changes.
For a manual review, use an authenticated GitHub CLI with read access.

```sh
uv run --python 3.13 --no-project --no-build --with pyyaml==6.0.3 \
    python -IB scripts/check_advisories.py
```

- Check **every registry package and version** in `Cargo.lock`, including
  transitive, development and target-specific entries. Check the Python
  build backend separately. Viafold currently has no Python runtime
  dependencies. Adding one requires extending this inventory.
- Read workflow jobs and steps. For each action, verify the release tag
  in the comment resolves to the pinned commit. Query the release
  version while keeping the full commit in the workflow. Review
  [GitHub's coverage of SHA pins](https://docs.github.com/en/code-security/concepts/supply-chain-security/dependabot-alerts)
  when assessing other alert sources.
- Query [GitHub's public advisories](https://docs.github.com/en/rest/security-advisories/global-advisories#list-global-security-advisories)
  for active reviewed and malware records. Only public package names,
  repository references and versions enter those requests. Exit 0 means
  no matches at that check, 1 means a match and 2 means the check was
  incomplete. Review any match privately before drawing conclusions
  about exposure. Resolve an incomplete check before releasing.

This check runs with CI and on demand. It cannot detect unpublished
issues, advisories added since the last run, or issues outside the
queried database. Check base images, compilers, optional analysis tools
and dependencies bundled by external actions separately.

## Operating boundary

- Run without elevated privileges, with restricted filesystem access and
  explicit process memory and CPU limits. Do not expose the stream as an
  unauthenticated service. Validate sizes, service calendars and allowed
  locations at the application boundary.
- The optional [local service](docs/http.md) accepts unauthenticated
  loopback clients. Other local users can read results and occupy all
  [connections and query slots](docs/http.md#limit-connections).
  Use process limits and bound the combined size of client pools.
  Never expose it via port forwarding. Use standard I/O or direct library
  calls when other users on the machine cannot be trusted.
- In the [private Compose example](docs/docker.md#serve-on-a-private-compose-network)
  only the gateway shares the server's network namespace. It checks the
  client certificate and host. Keep ports unpublished, trust the Docker
  host and restrict access to the CA and keys. Use the temporary
  certificates only for the demonstration. Every admitted client can
  access every graph.
- A [graph manifest](docs/graphs.md) grants every local client access
  to every configured network. Use private directories and immutable
  regular files. Apply external resource limits and include simultaneous
  revisions when measuring memory. Graph IDs do not isolate tenants.
- Only use trusted OSM, GTFS and saved graph files. Verify input provenance
  independently. A file checksum alone does not authenticate its sender.
- [Managed graph reuse](docs/installation.md#reuse-a-saved-graph-after-checking-its-inputs)
  requires stable sources and a private output directory. The file lock
  coordinates cooperating writers. The digest checks whether input bytes
  match and provides no proof of origin. Keep the graph and its lock
  away from untrusted writers.

- In-memory walking rows, the [last matrix layout](crates/kernel/src/itinerary/options/clocks/grid/cache.rs)
  and [endpoint traces](crates/kernel/src/itinerary/options/endpoints/cache.rs)
  can identify projected positions by street, offset and distance from
  the street. Recent projections can remain in memory until eviction or
  network drop. They are never saved in a graph.
  Treat live processes and memory dumps as sensitive. Keep independent
  processes for separate trust domains and stop them after use.
- Treat journey output as sensitive. The stream can include precise
  coordinates, stops and travel times. Never capture live payloads in
  routine logs or issue reports. Avoid shell histories containing trips.
- Keep data, private benchmarks, consumer code and graphs outside Git.
  Use synthetic tests. Review all staged paths before pushing.
- Before publishing a release, review the source history, dependency
  and data licenses, third-party notices, automation permissions and
  release scope. Routine package CI uses read-only repository permissions and
  discards packages. Treat [retained artifacts](docs/releasing.md#retain-one-approved-build)
  as public. Restrict the PyPI environment to the reviewed tag.
  Only the separate PyPI publishing job can request an identity token
  for the package. Keep that job free of repository code and long-lived keys.
  See the [license terms](LICENSE) and [source record](THIRD_PARTY.md).
- The [performance workflow](.github/workflows/performance.yml) uses
  fixed synthetic inputs. Never send private reports, raw requests,
  replies, paths or machine names to the archive. Pull requests and
  measurements have read access only. The isolated writer on trusted
  runs appends one aggregate to `performance-data` without a checkout.
  The [Pages workflow](.github/workflows/performance-pages.yml) reads
  that archive as data and builds from `main`. Only its deployment job
  gets Pages write and identity token permissions. Keep the environment
  restricted to `main` and do not execute code from a triggering run.
- Treat [retained Linux images](docs/releasing.md#publish-the-linux-image)
  as public too. Only the manual GHCR job may write packages. It accepts
  one reviewed two-platform digest from a successful main build. Keep
  checkouts, private keys, data mounts and long-lived registry credentials
  out of that job. Approve public visibility separately. Pin deployments
  by index digest and keep the previous image and graph for rollback.
