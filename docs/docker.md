# Run Viafold in Docker

Build a Linux image locally when you want the CLI and its runtime
together. The [Dockerfile](../Dockerfile) supports `linux/amd64` and
`linux/arm64`. It lives on the main branch after
[0.1.0](../RELEASES.md#010). The [published ZIP](installation.md#install-the-standalone-command)
remains the direct download for Linux x86-64. No container registry or
source checkout is needed to use that ZIP.

## Build the image

Run these commands from a trusted checkout with Docker and BuildKit.
The first build downloads pinned base images, the Python build tools
and locked Cargo dependencies. Check the [build context](../.dockerignore)
before using a remote builder. Keep real inputs, credentials and saved
graphs outside the checkout.

```sh
docker build --tag viafold:local .
docker run --rm --network none --read-only viafold:local --version
```

The version comes from [Cargo.toml](../Cargo.toml). Record the commit
and image ID too. The version alone cannot distinguish a development
build from the published command.

The build runs the [notice check](../scripts/check_notices.py), creates
the standalone CLI from the same wheel and runs the offline example.
Only the verified bundle enters the [Distroless CC](https://github.com/GoogleContainerTools/distroless)
runtime. The executable runs as UID and GID 65532, with `/graph` as
its working directory. Find the example, notices and Rust dependency
inventory under `/opt/viafold`. See [distribution terms](../THIRD_PARTY.md#binary-distribution-terms)
before redistributing any image.

## Build once and query offline

Start a fresh volume for this example. The first container can write
the graph. A second one opens the same volume read-only. No network
access or host port is required. In a POSIX shell, run

```sh
volume=$(docker volume create)
docker run --rm --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --cpus 1 --memory 256m \
  --mount "type=volume,source=$volume,target=/graph" \
  viafold:local build /opt/viafold/example/input demo.viafold

docker run --rm -i --network none --read-only --cap-drop ALL \
  --security-opt no-new-privileges --cpus 1 --memory 256m \
  --mount "type=volume,source=$volume,target=/graph,readonly" \
  viafold:local stream demo.viafold < examples/transfer.ndjson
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
records. The check removes its test volume. Only use images you trust.

[Container CI](../.github/workflows/containers.yml) uses separate Linux
runners for the two architectures and discards the images. Local
[emulation](https://docs.docker.com/build/building/multi-platform/#qemu)
can check behavior. Use native hosts for performance comparisons.
The [HTTP API](http.md) still binds to loopback. Keep the port private.
