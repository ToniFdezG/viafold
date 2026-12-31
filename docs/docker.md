# Run Viafold in Docker

Run the full CLI with Docker on Linux AMD64 or ARM64. Start in any
directory. Docker downloads the [public image](https://github.com/ToniFdezG/viafold/pkgs/container/viafold) on first use.
No sign-in, Git checkout or compiler is required.

```sh
docker run --rm --network none --read-only ghcr.io/tonifdezg/viafold:0.1.0-r1 demo
```

The example runs offline and in memory. Look for two rows with
`[15, 35]` and `[null, null]` minutes, followed by `{"type":"end","rows":2}`.
The two journeys arrive at 08:30:01. The latest feasible departure
is 07:58:58. See [why the second departure misses the bus](first-journey.md#compare-a-departure-with-a-deadline).

Replace `demo` with `--help` for the available commands or
`build --help` for the graph import options.

[Offline CLI](#build-once-and-query-offline) · [Your network](#use-your-own-network) · [Private Compose service](#serve-on-a-private-compose-network) · [Two graphs](#select-one-of-two-graphs)

## Pin the image

Use `ghcr.io/tonifdezg/viafold:0.1.0-r1` for this revision.
The unversioned image name selects `latest`, which can change.
For a repeatable deployment, use this two-platform digest. Docker
chooses the matching architecture.

```sh
export VIAFOLD_IMAGE=ghcr.io/tonifdezg/viafold@sha256:be4bf0eecb02fa6a746ad9a9c04fc29b542988deab83bcdc072ddd10212235c7
docker pull "$VIAFOLD_IMAGE"
docker run --rm --network none --read-only "$VIAFOLD_IMAGE" demo
```

The [build](https://github.com/ToniFdezG/viafold/actions/runs/52956765669) used [commit `825278d`](https://github.com/ToniFdezG/viafold/commit/825278dd4d6463476466ecdc983001991a3dd92b).
[Anonymous downloads](https://github.com/ToniFdezG/viafold/actions/runs/52959588619) checked both architectures.
`--version` reports the base CLI version `0.1.0`. Container revision
`r1` also includes the in-memory demo, per-command help and the
[optional TCP setting](http.md#send-small-responses-on-reused-connections)
added after the [0.1.0 ZIP](installation.md#install-the-standalone-command).
The image runs as UID and GID 65532 in `/graph` and exposes no port.
The [notices and inventory](../THIRD_PARTY.md#binary-distribution-terms)
are under `/opt/viafold`.

## Copy the examples from the image

For the saved graph and Compose examples, start in an empty directory.
Set `VIAFOLD_IMAGE` to the [pinned digest](#pin-the-image) or use
the versioned default below. Docker copies the files without starting
the container.

```sh
export VIAFOLD_IMAGE=${VIAFOLD_IMAGE:-ghcr.io/tonifdezg/viafold:0.1.0-r1}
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

## Use your own network

Set `VIAFOLD_IMAGE` as [above](#pin-the-image). Put your
[OSM and optional GTFS files](installation.md#your-first-network)
in `input/` and your [requests](protocol.md) in `requests.ndjson`.
Run the following from the parent directory. The host needs only the
input files and Docker. Use a fresh volume for a new network.

```sh
graph=$(docker volume create)
docker run --rm --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges \
  --mount "type=bind,source=$PWD/input,target=/input,readonly" \
  --mount "type=volume,source=$graph,target=/graph" \
  "$VIAFOLD_IMAGE" build /input network.viafold --reuse
docker run --rm -i --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges \
  --mount "type=volume,source=$graph,target=/graph,readonly" \
  "$VIAFOLD_IMAGE" stream network.viafold < requests.ndjson
```

UID 65532 needs read access to the inputs. Keep the volume name in
`$graph` and repeat only the last command to run more queries. To check
changed inputs, rerun the [builder with reuse](installation.md#reuse-a-saved-graph-after-checking-its-inputs)
on the same volume. Size CPU and memory limits for your network.
The limits in the previous example cover only a tiny fixture. Keep
the previous image and its graph until the replacement passes your checks.

## Build the image

Only developers changing the image need this step. From a trusted
checkout with Docker and BuildKit, run

```sh
docker build --tag viafold:local .
docker run --rm --network none --read-only viafold:local demo
```

The [Dockerfile](../Dockerfile) downloads pinned base images, Python
build tools and locked Cargo dependencies. Check the [build context](../.dockerignore)
before using a remote builder. Keep private inputs and credentials out
of the checkout. The build [checks notices](../scripts/check_notices.py),
packages the standalone command from the wheel and runs its example.
The [Distroless CC](https://github.com/GoogleContainerTools/distroless)
runtime includes that bundle, two synthetic feeds and the Compose files.
Set `VIAFOLD_IMAGE=viafold:local` before copying examples from a local build.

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
