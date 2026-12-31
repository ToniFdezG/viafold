# Security and privacy

Viafold processes trusted inputs on a local machine. The repository
and its workflow logs are public. [Report a vulnerability privately](https://github.com/ToniFdezG/viafold/security/advisories/new)
with a minimal synthetic reproduction and the affected revision.
Exclude credentials, environment dumps, passenger data and raw request
logs. Keep sensitive details out of issues and pull requests.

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
