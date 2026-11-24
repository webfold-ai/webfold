# Runtime-only image — copies in a host-built release binary rather than building from
# source in-container. webfold's Cargo.toml pulls four private gitlab.tas.twn.network repos
# over HTTPS; a container build sandbox has no git credentials for that by default. See
# Dockerfile.source for the from-source path (BuildKit secret-mounted credentials, CI use).
#
# Build (from bench/, after `cargo build --release` in ../webfold):
#   docker build -f Dockerfile --build-context webfold-release=../webfold/target/release -t webfold:local .
# Or, if CARGO_TARGET_DIR points elsewhere (this workspace uses /dev/shm/cargo-target-1000):
#   docker build -f Dockerfile --build-context webfold-release=/dev/shm/cargo-target-1000/release -t webfold:local .

FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=webfold-release webfold /usr/local/bin/webfold
RUN chmod +x /usr/local/bin/webfold

# CDP WebSocket port (matches `webfold headless serve <port>`'s default, 9222).
EXPOSE 9222

ENTRYPOINT ["/usr/local/bin/webfold"]
CMD ["headless", "serve", "9222"]
