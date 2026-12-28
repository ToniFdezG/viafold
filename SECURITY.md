# Security and privacy

Viafold is a local prototype for trusted inputs. Keep the GitHub project
private. Use the repository owner's private reporting channel for suspected
security issues. Send a minimal synthetic reproduction and the affected
revision. Exclude credentials, environment dumps, passenger data and raw
request logs.

## Operating boundary

- Run without elevated privileges, with restricted filesystem access and
  explicit process memory and CPU limits. Do not expose the stream as an
  unauthenticated service. Validate sizes, service calendars and allowed
  locations at the application boundary.
- The optional [local service](docs/http.md) accepts unauthenticated
  loopback clients. Other local users can read results and use query slots.
  Never expose it via port forwarding. Use standard I/O or direct library
  calls when other users on the machine cannot be trusted.
- Only use trusted OSM, GTFS and saved graph files. Verify input provenance
  independently. A file checksum alone does not authenticate its sender.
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
- Before a public release, review the entire history, dependency and data
  licenses, third-party notices, automation permissions and release scope.
  No public release or package upload is configured.
