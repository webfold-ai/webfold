# Webfold workers-rs adapter

Tracking: `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`. Partial port; not complete browser parity.

## Runs inside the Worker

All routes require the `WORKER_KEY` secret via `x-webfold-key`. No public default route or preview URL.

| Route | Execution |
| --- | --- |
| `GET /health` | Explicit local/host capability split |
| `POST /convert` | Raw UTF-8 HTML -> real Webfold Markdown |
| `POST /evaluate` | Supported standalone expressions through the existing lifter/VM; NOT a page DOM environment |
| `POST /fetch` | Workers Fetch -> Webfold extraction; operator-owned canonical HTTPS `FETCH_ORIGIN` only |
| `POST /dom` | Shared Webfold DOM parser -> serialized DOM; explicitly `scripts_executed: false` |
| `POST /screenshot` | Shared CSS/layout/font/PNG renderer -> 320x240 PNG, inside WASM, not a host screenshot proxy |

Body cap: 512 KiB, checked while streaming. Screenshot input: 64 KiB. Standalone script: 16 KiB,
256 reduction steps; those steps do not bound all parser recursion. Do not treat it as a general
arbitrary-script sandbox. Screenshots use inline styles/style blocks and the renderer's no-external-images
path; no external stylesheet/image acquisition is claimed. Snapshot DOM is not a recording.

Fetch manually checks each redirect against the configured origin, with five-hop/512 KiB/20 s limits.
Only UTF-8 content is converted. Origin allowlisting is not DNS-pinning: configure a trusted public origin.
Proxying, backend rate limiting and cache bypass fail explicitly rather than silently dropping options.

## Real private AT-SPI2 access

The Worker forwards streaming bodies/WebSocket upgrades through `WEBFOLD_HOST`, retaining capability
tokens, replacing caller tenant selection with `HOST_TENANT`, and removing its own secret and spoofable
forwarded-client identity. A service binding designates another Worker service; production native-host
routing needs the appropriate controlled ingress/Container adapter. It is not an arbitrary bus URL.

Build `computer-gateway` with `--features a11y`. For the process backend, `POST /v1/computers` with
`{"a11y":true}` uses the existing `A11yBackend` private bus. Other backends fail explicitly for this option.
`GET /v1/computers/{id}/a11y` upgrades to a WebSocket carrying JSON-RPC messages and requires the ordinary
tenant/peer/Origin checks plus a Bearer Computer token. It embeds the existing `Toolbox::for_bus`, not a
parallel action implementation. View/control tokens remain read-only; operator actions retain the
Computer's takeover gate. Connections reauthenticate during requests and idle periods, honor revocation,
share connection limits, rate-limit messages and refuse tree depths over 32. No raw D-Bus TCP listener
or caller-selected bus address exists.

The live test exercises **workers-rs WASM -> workerd external service binding -> native gateway -> real
private D-Bus/AT-SPI registry**. It reads a real private bus tree and checks read-only denial. It does not
establish new GTK/Qt action coverage: existing library action tests remain the evidence for those effects.

## Commands

Install the WASM target, `worker-build 0.9.0`, and `npm ci` here.

```
cargo test --lib
cargo clippy --lib --target wasm32-unknown-unknown --no-deps -- -D warnings
worker-build --release
npm run check:deploy
```

From the repository root, after building the Worker:

```
TMPDIR=<short-owned-cache-dir> cargo test -p computer-gateway --features a11y --test a11y_worker_bridge -- --include-ignored --nocapture
```

The native test creates/cleans its own gateway, Computers and buses; Miniflare receives scoped test
credentials through child environment variables. `bridge-smoke.mjs` also checks local DOM and actual PNG
pixels: red and blue CSS must produce different PNGs. The opt-in test is ignored by default because it
requires the separately built Worker/npm dependencies; the recorded validation explicitly included it.

For standalone local probes create ignored `.dev.vars` with synthetic `WORKER_KEY=local-test-only`
and `FETCH_ORIGIN=https://example.com`, run `npm run dev -- --ip 127.0.0.1 --port 8798`, then
`python3 smoke.py`. No production secret or cloud deployment is supplied by this repository.

## Evidence and remaining boundary

Named baseline: `63e6032`, reconstructed as a read-only archive using the same pinned Apeiron source.
- Webfold library: 1,895 passed / 4 ignored before and after parser relocation; headless subset 44 passed.
- Gateway library: 18 -> 19 passed; 3 new native/workerd bridge integration tests passed, including the opt-in.
- Worker adapter: 4 -> 6 passed. MCP library: 17 passed.
- Gateway Clippy: 0 -> 0 warnings, adapter Clippy: 0 warnings. Dependencies still emit portable-core warnings;
  this is not a clean full-workspace claim.
- Negative controls: removing private-bus wrapping fails the bus test; replacing screenshot input with
  constant HTML fails the CSS/pixel test. Both sources restored, clean tests pass.
- Release WASM + deployment dry-run pass: 2,062.78 KiB upload / 877.38 KiB gzip after adding rendering.

Remaining: extract the existing native Engine/CDP page interpreter and timer/session lifecycle for actual
page-JavaScript execution in Workers; wire existing DOM recording/replay there without creating a parallel
recorder; finish production host binding configuration. The existing Engine still depends on native
NetCtx/Hub/service-worker/IndexedDB/runtime components (`src/engine.rs`), so `/evaluate` is not misrepresented
as that port. The resolved native recording capability is not reopened or declared absent.

Apeiron submodule fix `595d783` is local/unpushed; publish that dependency before distributing a clean
clone. No paid deployment, push, Kitesurf parity or performance-superiority claim has been made.
