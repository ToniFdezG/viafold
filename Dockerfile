# Build a platform-specific archive using the same packaging path as the CLI.
FROM ghcr.io/astral-sh/uv:0.12.24@sha256:3af4716e991d6956a41e573eab705d0ee08500cd829ed30293eb8472f372c65a AS uv
FROM rust:1.97.1-slim-bookworm@sha256:2775a09d208ff0d7c1f50490c45b62db929e87ba1dcbc3f2132ac71a704bcdd3 AS build
COPY --from=uv /uv /usr/local/bin/uv
ENV RUSTUP_TOOLCHAIN=1.97.1 UV_PYTHON=3.13.16
WORKDIR /build/source
RUN uv python install 3.13.16

# Keep large graph directories outside the build even on a developer checkout.
COPY Cargo.lock Cargo.toml rust-toolchain.toml ./
COPY crates/kernel/ crates/kernel/
COPY src/ src/
COPY licenses/ licenses/
COPY scripts/ scripts/
COPY python/ python/
COPY tests/fixtures/ tests/fixtures/
COPY examples/transfer.ndjson examples/
COPY LICENSE README.md THIRD_PARTY.md pyproject.toml ./
ARG TARGETARCH
RUN case "$TARGETARCH" in amd64|arm64) ;; *) exit 1 ;; esac && \
    sha256sum --check --quiet licenses/SHA256SUMS && \
    cargo fetch --locked && \
    uv run --no-project python -IB scripts/check_notices.py && \
    uv run --no-project python -IB scripts/package.py
RUN --network=none uv run --offline --no-project python -IB scripts/package_cli.py dist/*.whl && \
    uv run --offline --no-project python -IB scripts/check_cli.py dist/*.zip && \
    uv run --offline --no-project python -IB -m zipfile -e dist/*.zip /bundle && \
    chmod 0755 /bundle/viafold && mkdir /graph

FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
LABEL org.opencontainers.image.title="Viafold" \
      org.opencontainers.image.description="Multimodal journey planning, travel time matrices and accessibility with one street and transit graph." \
      org.opencontainers.image.source="https://github.com/ToniFdezG/viafold"
COPY --from=build /bundle/ /opt/viafold/
COPY docker/compose.yaml docker/compose.graphs.yaml docker/graphs.json docker/demo-certs docker/nginx.conf /opt/viafold/example/docker/
COPY tests/fixtures/weekday.zip tests/fixtures/mixed_clock.zip /opt/viafold/example/clocks/
COPY --from=build --chown=65532:65532 /graph /graph
WORKDIR /graph
USER 65532:65532
ENTRYPOINT ["/opt/viafold/viafold"]
CMD ["--version"]
