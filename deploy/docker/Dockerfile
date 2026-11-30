# syntax=docker/dockerfile:1.7
#
# webfold flaresolverr-compatible HTTP service on Alpine (musl libc).
#
# STATUS: UNVERIFIED. This file has not been built. The authoring environment could not reach the
# private git dependencies (Ptyktos/*), so no image was produced. See docs/PLATFORMS.md.
#
# Build from the repository root (BuildKit is required for --secret):
#   DOCKER_BUILDKIT=1 docker build -f deploy/docker/Dockerfile \
#     --secret id=cargo_substrate_token,env=CARGO_SUBSTRATE_TOKEN \
#     -t webfold-flaresolverr:dev .
#
# The token is mounted only for the build RUN step and is never written to an image layer.

ARG RUST_VERSION=1.97.0
ARG ALPINE_VERSION=3.23

# ---------------------------------------------------------------------------------------------
# Builder: the toolchain is pinned by rust-toolchain.toml (channel 1.97.0). The image tag is
# kept in step with that file by RUST_VERSION; rustup will still honour the file if they differ.
# ---------------------------------------------------------------------------------------------
FROM rust:${RUST_VERSION}-alpine AS builder

# Native build requirements found in Cargo.lock for the default feature set on musl:
#   musl-dev, gcc, make      C toolchain for ring, zstd-sys, libsqlite3-sys (bundled), aws-lc-sys
#   cmake                    aws-lc-sys (via rustls -> aws-lc-rs) drives CMake
#   perl                     aws-lc-sys build scripts
#   git                      git dependencies are fetched with the git CLI (CARGO_NET_GIT_FETCH_WITH_CLI)
#   pkgconf                  pkg-config probing by build scripts
#   ca-certificates          HTTPS for git and crates.io
RUN apk add --no-cache musl-dev gcc make cmake perl git pkgconf ca-certificates

WORKDIR /src
COPY . .

# Build the flaresolverr-compatible service. Cache mounts keep the registry, git checkouts and
# target directory out of the image. The binary is copied to /out inside the same RUN, because the
# target cache mount is not visible to later steps.
#
# The git rewrite mirrors .github/workflows/ci.yml exactly (same credential, same two rules), but
# passes it through GIT_CONFIG_* environment variables for this one command instead of writing
# ~/.gitconfig, so nothing lands in a layer.
RUN --mount=type=secret,id=cargo_substrate_token \
    --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    set -eu; \
    token_file=/run/secrets/cargo_substrate_token; \
    if [ ! -s "$token_file" ]; then \
      echo "cargo_substrate_token secret is missing or empty" >&2; exit 1; \
    fi; \
    token="$(cat "$token_file")"; \
    export CARGO_NET_GIT_FETCH_WITH_CLI=true; \
    export GIT_CONFIG_COUNT=2; \
    export GIT_CONFIG_KEY_0="url.https://x-access-token:${token}@github.com/.insteadOf"; \
    export GIT_CONFIG_VALUE_0="https://github.com/"; \
    export GIT_CONFIG_KEY_1="url.https://x-access-token:${token}@github.com/Ptyktos/.insteadOf"; \
    export GIT_CONFIG_VALUE_1="https://gitlab.tas.twn.network/twn/ptyktos/"; \
    cargo build --release --locked -p webfold --bin flaresolverr; \
    install -D -m 0755 target/release/flaresolverr /out/flaresolverr; \
    unset token

# ---------------------------------------------------------------------------------------------
# Runtime: no compiler, no shell requirement for the service itself (the ENTRYPOINT is the binary).
# curl is present for the HEALTHCHECK and for the curl-backed proxy path in src/headless.rs and
# src/fetch.rs, which shells out to curl. tzdata lets chrono resolve named time zones.
# ---------------------------------------------------------------------------------------------
FROM alpine:${ALPINE_VERSION} AS runtime

ARG WEBFOLD_VERSION=0.1.0

RUN apk add --no-cache ca-certificates curl tzdata \
 && addgroup -S -g 10001 webfold \
 && adduser -S -D -H -h /nonexistent -s /sbin/nologin -u 10001 -G webfold webfold

COPY --from=builder /out/flaresolverr /usr/local/bin/flaresolverr

# HOST=0.0.0.0 is required inside a container: the binary defaults to 127.0.0.1 (src/bin/flaresolverr.rs
# listener_host). The API has no authentication, so publish the port only to trusted callers.
ENV HOST=0.0.0.0 \
    PORT=8191 \
    PROMETHEUS_ENABLED=false \
    PROMETHEUS_PORT=8192 \
    TMPDIR=/tmp \
    TZ=UTC

USER 10001:10001
EXPOSE 8191

# Real endpoint: GET /health returns "OK" (src/bin/flaresolverr.rs, route_sync /health).
# The port is fixed to 8191 here; if PORT is changed, change this check too.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD ["curl", "-fsS", "-o", "/dev/null", "http://127.0.0.1:8191/health"]

LABEL org.opencontainers.image.title="webfold-flaresolverr" \
      org.opencontainers.image.description="webfold native engine serving the flaresolverr-compatible POST /v1 API" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.source="https://github.com/webfold-ai/webfold" \
      org.opencontainers.image.version="${WEBFOLD_VERSION}" \
      org.opencontainers.image.vendor="webfold"

ENTRYPOINT ["/usr/local/bin/flaresolverr"]
