# Run Viafold in Docker

Build a Linux image locally when you want the CLI and its runtime
together. The [Dockerfile](../Dockerfile) supports `linux/amd64` and
`linux/arm64`. It lives on the main branch after
[0.1.0](../RELEASES.md#010). The [published ZIP](installation.md#install-the-standalone-command)
remains the direct download for Linux x86-64. No container registry or
source checkout is needed to use that ZIP.

[Offline CLI](#build-once-and-query-offline) · [Private Compose service](#serve-on-a-private-compose-network) · [Two graphs](#select-one-of-two-graphs)

## Build the image

Run these commands from a trusted checkout with Docker and BuildKit.
The first build downloads pinned base images, the Python build tools
and locked Cargo dependencies. Check the [build context](../.dockerignore)
before using a remote builder. Keep real inputs, credentials and saved
graphs outside the checkout.

```sh
docker build --tag viafold:local .
docker run --rm --network none --read-only viafold:local --version
docker run --rm --network none --read-only viafold:local demo
```

The [demo](installation.md#try-the-cli-without-any-files) runs all five
records in memory. It needs no volume or local data. Try `build --help`
in place of `demo` for the graph import options.

The version comes from [Cargo.toml](../Cargo.toml). Record the commit
and image ID too. The version alone cannot distinguish a development
build from the published command.

The build runs the [notice check](../scripts/check_notices.py), creates
the standalone CLI from the same wheel and runs the offline example.
The [Distroless CC](https://github.com/GoogleContainerTools/distroless)
runtime includes that bundle, two synthetic feeds and the Compose files.
The executable runs as UID and GID 65532, with `/graph` as
its working directory. Find the example, notices and Rust dependency
inventory under `/opt/viafold`. See [distribution terms](../THIRD_PARTY.md#binary-distribution-terms)
before redistributing any image.

## Copy the examples from the image

For the saved graph and Compose examples, start in an empty directory.
Copy the inputs, requests and configuration from the same image you
will run. `docker create` does not start the process.

```sh
export VIAFOLD_IMAGE=viafold:local
container=$(docker create --network none --read-only "$VIAFOLD_IMAGE")
docker cp "$container:/opt/viafold/example" ./example
docker rm "$container"
cd example
```

Check the [source of the fixtures](../THIRD_PARTY.md#binary-distribution-terms)
before redistributing them. The generator creates the keys locally
when you start the Compose example.

## Build once and query offline

[Copy the examples](#copy-the-examples-from-the-image) and stay in
`example/`. Start a fresh volume. The first container can write
the graph. A second one opens the same volume read-only. No network
access or host port is required. In a POSIX shell, run

```sh
volume=$(docker volume create)
docker run --rm --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --cpus 1 --memory 256m \
  --mount "type=volume,source=$volume,target=/graph" \
  "$VIAFOLD_IMAGE" build /opt/viafold/example/input demo.viafold

docker run --rm -i --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --cpus 1 --memory 256m \
  --mount "type=volume,source=$volume,target=/graph,readonly" \
  "$VIAFOLD_IMAGE" stream demo.viafold < transfer.ndjson
```

Expect two rows with `[15, 35]` and `[null, null]` minutes followed by
an `end` record with `rows: 2`. Both [journeys](first-journey.md#compare-a-departure-with-a-deadline)
arrive at 08:30:01. The latest departure is 07:58:58. A missing row or
a partial response is an error. Repeat the second command to reuse
the saved graph. When finished with this **disposable** example, remove
only its volume with `docker volume rm "$volume"`.

For [your own inputs](installation.md#your-first-network), mount a trusted
directory with `--mount "type=bind,source=$input,target=/input,readonly"`
on the builder and use `build /input network.viafold` in a new volume.
Set `input` to an absolute path. UID 65532 must be able to read those
files. Keep input and output mounts separate. Size the memory and CPU
limits for your network. The example limits only cover a tiny fixture.
Keep the previous image and its graph until the replacement passes
your checks.

## Verify the image

On a Linux host with the same CPU architecture as the image, select
`amd64` or `arm64` for `arch`. Use the [development tools](../CONTRIBUTING.md#verification).

```sh
arch=amd64
uv run --no-project --python 3.13 python -IB scripts/check_container.py viafold:local --arch "$arch"
```

The [check](../scripts/check_container.py) inspects the image by ID,
compares the bundle with the source and checks the dependency graph.
It runs the extracted command on the host. On another operating system,
pass `--native /absolute/path/to/viafold` for a matching host build.
Two independent readers must reproduce every byte of the five native
records. The in-memory demo must also agree without a mount. Pass
`--previous IMAGE` to build with a previous local image, read with both
versions and return to the original reader on the same volume. The check
removes its test volume. Only use images you trust.

[Container CI](../.github/workflows/containers.yml) uses separate Linux
runners for the two architectures. Routine runs discard the images.
Maintainers can [retain a reviewed build](releasing.md#publish-the-linux-image)
for a separate GHCR publication. Local
[emulation](https://docs.docker.com/build/building/multi-platform/#qemu)
can check behavior. Use native hosts for performance comparisons.
The [HTTP API](http.md) still binds to loopback. Keep the port private.

## Serve on a private Compose network

Use this example for mutually trusted clients on one Docker host. The
[Compose file](../docker/compose.yaml) keeps the Viafold listener on
loopback. A separate [NGINX gateway](../docker/nginx.conf) shares
its network namespace. The client connects by service name over
mutual TLS. No port is published on the host.

<picture>
  <source media="(max-width: 720px)" srcset="assets/compose-narrow.svg">
  <img src="assets/compose.svg" width="100%" alt="The offline builder reads /input and writes the graphs volume. Viafold mounts it read-only. Clients use mutual TLS on viafold:8443. Only the gateway forwards to the loopback listener on port 8787.">
</picture>

### Start with the transfer example

First [copy the examples](#copy-the-examples-from-the-image). Use a
non-root account, a POSIX shell, OpenSSL and Docker Compose with
`up --wait`. Run these commands from `example/` in the same shell.
A fresh project name keeps its volume separate from other runs.

```sh
export COMPOSE_FILE="$PWD/docker/compose.yaml"
export COMPOSE_PROJECT_NAME="viafold-demo-$(openssl rand -hex 6)"
export VIAFOLD_INPUT="$PWD/input"
export VIAFOLD_TLS_USER="$(id -u):$(id -g)"
VIAFOLD_TLS_DIR=$(sh docker/demo-certs)
export VIAFOLD_TLS_DIR
docker compose --profile tools pull gateway client
docker compose run --rm -T builder </dev/null
docker compose up -d --wait --wait-timeout 60
docker compose run --rm -T client </dev/null
```

The [certificate helper](../docker/demo-certs) creates a private directory
under the system temporary directory. It makes a one-day CA, server
certificate and client certificate, then discards the CA key. Keep
the directory outside the checkout. The client and gateway must
be able to read their own key as the numeric certificate owner.
Do not make keys world-readable to work around UID mapping problems.

Expect `{"status":"created"}` from the first build and
`{"status":"ready"}` from the authenticated client. The
[managed builder](installation.md#reuse-a-saved-graph-after-checking-its-inputs)
returns `reused` for the same inputs. Its network is disabled.
It reads `/input` and is the only service with write access to
the graph volume. The running server sees `/graph` read-only.

```sh
head -n 1 transfer.ndjson | docker compose run --rm -T client \
  -H 'Content-Type: application/json' --data-binary @- \
  https://viafold:8443/v1/query
```

Check for the same two rows and the same terminal count as in the
[offline example](#build-once-and-query-offline). One POST carries
one JSON request. In a real client check the HTTP status, parse each
record and reject partial output. Use `docker compose down` followed
by `docker compose up -d --wait` to recreate both services on the
existing volume. Repeat the matrix without running the builder.

### Select one of two graphs

Keep the same shell and project name. This variation uses the
[two-network example](graphs.md#start-with-two-networks) with one
feed name and two time zones. Stop the services and keep the volume.
The mode changes grant the builder read access only to synthetic
copies inside a private temporary directory.

```sh
docker compose down
inputs=$(mktemp -d)
mkdir "$inputs/first" "$inputs/second"
cp input/grid.osm.pbf "$inputs/first/"
cp input/grid.osm.pbf "$inputs/second/"
cp clocks/weekday.zip "$inputs/first/shared.zip"
cp clocks/mixed_clock.zip "$inputs/second/shared.zip"
chmod 755 "$inputs/first" "$inputs/second"
chmod 644 "$inputs"/first/* "$inputs"/second/*
for name in first second
do
  VIAFOLD_INPUT="$inputs/$name" docker compose run --rm -T builder \
    build /input "$name.viafold" --reuse </dev/null
done
export COMPOSE_FILE="$COMPOSE_FILE:$PWD/docker/compose.graphs.yaml"
docker compose up -d --wait --wait-timeout 60
for graph in early late
do
  docker compose run --rm -T client -H "Viafold-Graph: $graph" \
    -H 'Content-Type: application/json' \
    --data '{"op":"clock","date":20260715,"times":[{"at_s":28800}]}' \
    https://viafold:8443/v1/query </dev/null
done
```

The same 08:00 local clock gives **2026-07-15 12:00 UTC** on
`early` and **2026-07-14 23:00 UTC** on `late`. Check the date.
The IDs select independent graphs. A trip cannot cross between them.

The [override](../docker/compose.graphs.yaml) mounts a
[manifest](../docker/graphs.json) and checks resident graphs for
replacement every five seconds. The unqualified readiness probe
checks the directory. Use `/readyz` with `Viafold-Graph` to check a
specific graph. A cold or evicted graph returns 503 until a query
or inventory request loads it. A bad replacement leaves the previous
valid view in place under its age policy. See [graph reservations](graphs.md#size-the-shared-budget)
before changing the allowance or loading larger files.

### Stop and clean up

Use `docker compose stop` to stop the gateway before Viafold. The
gateway and server each allow 25 seconds to drain, within a 30-second
stop period per service. Check the [final response](http.md#stop-a-server)
even after a clean exit. Use `docker compose down` to retain graphs.
For this **disposable project only**, use
`docker compose down --volumes` to remove its graph volume. Remove the
temporary certificate directory and the synthetic input directory
after checking the values of `VIAFOLD_TLS_DIR` and `inputs`.

### Bound access and concurrency

- Only trust the Docker host, its administrators, the gateway and
  the client identities admitted by the same CA. All admitted clients
  can query every graph. Keep different trust domains separate.
  Leave the Compose network [internal](https://docs.docker.com/reference/compose-file/networks/#internal).
  Do not publish ports or attach unrelated containers to the server's
  [network namespace](https://docs.docker.com/reference/compose-file/services/#network_mode).
- NGINX [verifies client certificates](https://nginx.org/en/docs/http/ngx_http_ssl_module.html#ssl_verify_client)
  and requires the authority `viafold:8443`. It sets the upstream
  host to `127.0.0.1:8787`. Viafold still rejects origins and URL
  queries. Client access logging, automatic upstream retries and
  [proxy buffering](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_buffering)
  are disabled. Keep request data out of logs. For longer use, manage
  keys, certificate rotation and revocation outside the example.
- The gateway accepts bodies up to 1 MiB. It rejects `Expect` with
  417. A proxy cannot provide the server's direct
  [admission handshake](python.md#wait-before-uploading-a-large-request).
  The gateway allows 128 connections per worker, including
  upstream connections. The service has 16 connection slots, two
  active workers, two routing threads and four waiting places with
  a 100 ms queue deadline. [Busy responses](http.md#handle-failures)
  remain possible when readiness is green.
- Each service has a one-CPU quota, 256 MiB memory limit and
  64-process limit. These are small example settings. Size the server
  from observed peak memory, including simultaneous graph revisions.
  Keep the [TCP default](http.md#send-small-responses-on-reused-connections)
  unless measurements favor another setting. Set
  `VIAFOLD_TCP_NODELAY=on` before starting both services to test short
  writes. Compare [all replies and costs](measurements/container-http.md).
  The published 0.1.0 command predates that option.

### Check the deployment

From the repository root on a local Docker host, run

```sh
uv run --no-project --python 3.13 python -IB scripts/check_compose.py viafold:local
```

The [check](../scripts/check_compose.py) creates its own project and
removes its volume on exit. It compares all five HTTP records before
and after restart with the CLI, exercises clock selection, replaces a
live graph, then forces eviction under a 32 MiB application allowance.
It inspects resource limits and shutdown codes. The
[test client](../scripts/check_compose_client.py) verifies certificate
and host checks, direct port isolation, the effect of occupying both
workers, a [single-connection limit](../docker/compose.limited.yaml)
and recovery. These checks cover behavior on small inputs.
Measure sustained throughput and end-to-end TLS cost on the intended
deployment.

The example pulls pinned [NGINX](https://hub.docker.com/_/nginx)
and [curl](https://hub.docker.com/r/curlimages/curl) images.
The test adds a separate [Python client](../docker/compose.check.yaml).
None is installed in the Viafold image.
