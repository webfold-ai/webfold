# webfold container image (Alpine, musl)

Status: **unverified.** The Dockerfile has not been built. The authoring environment could not
fetch the private `Ptyktos/*` git dependencies, so no image has been produced or run. Syntax of
the Dockerfile and the context ignore file has not been linted with hadolint either.

What the image runs: `/usr/local/bin/flaresolverr`, the flaresolverr-compatible HTTP service
(`POST /v1`, `GET /health`, optional Prometheus `GET /metrics`). It is a long-running network
service. The stdio MCP server (`webfold-mcp`) and the one-shot CLIs are not in this image.

## Build

Run from the repository root. BuildKit is required for `--secret`.

```sh
export CARGO_SUBSTRATE_TOKEN=...   # same secret the CI uses; read access to the Ptyktos GitHub org

DOCKER_BUILDKIT=1 docker build \
  -f deploy/docker/Dockerfile \
  --secret id=cargo_substrate_token,env=CARGO_SUBSTRATE_TOKEN \
  -t webfold-flaresolverr:dev .
```

The secret is mounted at `/run/secrets/cargo_substrate_token` for the single build step only. It
is not passed as `ARG` or `ENV`, and the build does not write `~/.gitconfig`, so it does not
appear in `docker history` or in any layer. Do not use `--build-arg` for the token.

To pin a different toolchain or base image:

```sh
docker build -f deploy/docker/Dockerfile --build-arg RUST_VERSION=1.97.0 --build-arg ALPINE_VERSION=3.23 ...
```

`RUST_VERSION` should match `rust-toolchain.toml`.

## Run

```sh
docker run --rm -p 8191:8191 --read-only --tmpfs /tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  webfold-flaresolverr:dev

curl -fsS http://127.0.0.1:8191/health        # expect: OK
curl -fsS -X POST http://127.0.0.1:8191/v1 \
  -H 'Content-Type: application/json' \
  -d '{"cmd":"request.get","url":"https://example.com","maxTimeout":60000}'
```

Environment variables read by the binary (`src/bin/flaresolverr.rs`, `main`):

| Variable | Image default | Binary default | Meaning |
|---|---|---|---|
| `HOST` | `0.0.0.0` | `127.0.0.1` | Listen address. Loopback default is kept for non-container use. |
| `PORT` | `8191` | `8191` | API port. |
| `PROMETHEUS_ENABLED` | `false` | `false` | `true` or `1` starts a second listener. |
| `PROMETHEUS_PORT` | `8192` | `8192` | Metrics port, on the same `HOST`. |
| `TEST_URL` | unset | unset | Optional startup reachability probe. Unset means no outbound call at start. |

The API has no authentication. Anyone who can reach port 8191 can make the service fetch arbitrary
URLs. Publish it only to trusted callers, on a private network or behind your own gateway.

## Security posture of the image

- Non-root: numeric user `10001:10001`, no login shell, no home directory.
- Runtime base is `alpine` with `ca-certificates`, `curl` and `tzdata`. No compiler, no git, no
  Rust toolchain.
- Works with a read-only root filesystem if `/tmp` is writable (`--tmpfs /tmp`). The binary sets no
  other write paths in the flaresolverr code path; this has not been verified by running it.
- `HEALTHCHECK` calls `GET /health` on port 8191. Kubernetes ignores the image HEALTHCHECK and uses
  the probes in `deploy/k8s/`.

## Musl notes

See `docs/PLATFORMS.md`, section "Alpine / musl risks". Short version: the dependency closure has
C code (`ring`, `aws-lc-sys`, `zstd-sys`, `libsqlite3-sys` bundled) that is expected to build with
the Alpine C toolchain, and DNS behaviour differs from glibc. Neither has been tested here.
