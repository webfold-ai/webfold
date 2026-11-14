# Webfold Workers adapter — initial runnable slice

Tracking: `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`.

This is a real workers-rs WASM Worker, not a native executable wrapped in a process launcher.
It currently runs HTML conversion, bounded standalone lifted expressions and an operator-origin-scoped
Workers Fetch backend locally. It is **not yet the complete Webfold browser running in an isolate**.

## Routes

All routes require `x-webfold-key`, compared against the `WORKER_KEY` secret. Missing configuration
fails closed. Set secrets with Wrangler's documented secret mechanism, never commit real credentials.

- `GET /health`: reports local capabilities and host requirements.
- `POST /convert`: raw UTF-8 HTML body; returns real Webfold Markdown/block counts.
- `POST /evaluate`: raw supported expression body; invokes the real lifter and VM, not JavaScript eval
  on the Worker's host global. Limited to 16 KiB and 256 reduction steps. This does not provide a DOM,
  browser timers or arbitrary page-script compatibility; VM reduction steps do not bound all parser
  recursion. Treat this as a restricted authenticated interface, not an arbitrary-script sandbox.
- `POST /fetch`: raw HTTPS URL body; fetches through Workers and extracts the result. Configure a
  canonical HTTPS `FETCH_ORIGIN`. Every redirect must remain on that operator-configured origin;
  redirects are manual, capped at five; response body capped at 512 KiB; acquisition deadline 20 s.
  UTF-8 only. The allowlist is not a DNS-pinning SSRF implementation: operators must select a trusted
  public origin. Request body cap is 512 KiB, enforced while reading the stream.
- `/cdp`, `/mcp`, `/v1/computers` and descendants: streaming/upgrade-preserving dispatch through
  `WEBFOLD_HOST`, a Workers service binding. `HOST_TENANT` is operator-owned; caller tenant headers
  are overwritten, Worker secret removed, underlying capability credentials preserved. Missing binding
  or tenant returns 503. No caller-selected host URL or bus socket address is accepted.

## Desktop/AT-SPI2 placement

Webfold already owns private accessibility buses: `computer-session::a11y::A11yBackend`,
`computer-session::a11y::authorize`, and `mcp_server::tools::Toolbox::for_bus`. Reuse those boundaries.
The Worker can have authenticated access to that bus through its host service, without moving the bus,
its applications or its Unix EXTERNAL-auth identity into the Worker. Do not export a raw unauthenticated
D-Bus TCP port. Reads/actions must retain per-Computer token scope, fencing, takeover and revocation.

`WEBFOLD_HOST` binds another Worker service, not an arbitrary native URL. That service must expose the
existing host protocols through the appropriate controlled ingress/Container path. **No such binding
was configured in this validation, and the live AT-SPI round trip is not established by this adapter.**
Nor does this route declaration create an HTTP endpoint for an existing stdio-only MCP process.

## Build and local validation

Install `wasm32-unknown-unknown`, `worker-build 0.9.0`, and run `npm ci` here.

```
cargo test --lib
cargo clippy --lib --target wasm32-unknown-unknown --no-deps -- -D warnings
worker-build --release
npm run check:deploy
npm run dev -- --ip 127.0.0.1 --port 8798 --inspector-port 9298
```

Create an ignored `.dev.vars` only for the finite local smoke probes:

```
WORKER_KEY=local-test-only
FETCH_ORIGIN=https://example.com
```

Then `python3 smoke.py`. This credential is synthetic and is not a production secret. Public fetching
is a connectivity probe, not a deterministic fixture benchmark. No cloud deployment was performed;
`workers_dev` and preview URLs are disabled. Deployment needs real authentication/bindings configured.

## Verification and remaining work

Observed on this worktree:
- Baseline `origin/main@26dcdf6`: core WASM build fails at Apeiron's 32-bit `MAX_K` constant.
- Upstream Apeiron `85b404b` fixes that constant; a further key-packing fix in the submodule widens
  before a 42-bit shift. Two new boundary tests pass. This dependency change is local/unpushed.
- Portable core WASM check passes with `workers-core,bundled-fonts`; native-only modules no longer
  leak into that selected surface. Plain no-default builds without `workers-core` are not claimed fixed.
- Adapter: 4 tests pass (new target, no prior adapter tests); 0 adapter Clippy warnings with `--no-deps`.
  Dependencies emit 43 Webfold and 42 Apeiron WASM warnings; this is not a clean full-workspace gate.
- Real release WASM packaging and Wrangler deployment dry-run pass: 782.50 KiB upload, 269.92 KiB gzip
  at the recorded dry run. This is package size, not runtime RSS or throughput.
- Local workerd: 8 probes pass. Wrong/missing auth gives 401; unconfigured host gives 503; oversized
  input gives 413; unauthorized origin gives 502; conversion/expression/allowed fetch execute.
- Negative control replaces secret comparison with self-comparison: wrong-key test fails; restoring
  original comparison returns 4/4 green. Local listener was stopped before mutation.

Remaining to satisfy the full six-step request:
1. Separate portable DOM construction/page execution from native Engine/CDP host coupling.
2. Implement session/timer lifecycle in the Workers host without per-request state leakage.
3. Exercise full CDP interaction, screenshots and DOM recording with the actual engine, not only
   forward declarations or an arithmetic-expression probe.
4. Configure and verify the live host-service/private-AT-SPI bus connection, including revocation,
   cross-Computer denial, read-only access and takeover-fenced actions.
5. Run native regression gates and compare results against a named pre-change baseline before merge.

No claim of Kitesurf parity, complete browser portability, deployment readiness or benchmark superiority.
Partial evidence was recorded on Operately using parent_type=project_task. The task remains incomplete.
