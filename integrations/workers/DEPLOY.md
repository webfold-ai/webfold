# Production deployment

**Deployed 2026-11-15** to `https://webfold-worker.dev-160.workers.dev` (account clay@twn.systems,
version `dc46f953`). KV namespace `STORE` (`34c4677a3b4d46189bcf344b8f125cf7`) is bound; `WORKER_KEY`
is a deployed secret (kept out of the repo; the operator holds it). `workers_dev` URL is enabled;
every route still requires the secret.

Post-deploy verification against the live URL (2026-11-15): 401 without the secret on all routes;
`/health`, `/convert`, `/dom`, `/evaluate` return correct results; `/screenshot` returns a real PNG;
WSS `/session` completes load, arbitrary `eval_js` (`Num(42)` with persistent globals), a JS timer
whose mutation appears in the streamed recording, and KV `checkpoint`/`restore` with epoch advance.

To redeploy:

```bash
cd integrations/workers
PATH="$HOME/.cache/kitesurf-eval/tools/bin:$PATH" npx wrangler deploy
```

Original bootstrap sequence (kept for a fresh account):

```bash
cd integrations/workers
wrangler login                      # or: export CLOUDFLARE_API_TOKEN=...
npx wrangler kv namespace create STORE   # note the returned id
# add to wrangler.toml:
#   [[kv_namespaces]]
#   binding = "STORE"
#   id = "<id>"
npx wrangler secret put WORKER_KEY       # strong random, never committed
npx wrangler secret put FETCH_ORIGIN     # optional: canonical HTTPS origin for /fetch
npx wrangler deploy
```

Pre-deployment state: release WASM builds (`worker-build --release`), the deployment dry-run passes
(`npm run check:deploy`), `workers_dev` and preview URLs are disabled in config, every route
requires the `WORKER_KEY` secret, and `/session` requires a WebSocket upgrade on top. No
unauthenticated public surface is configured. The host-binding paths (`WEBFOLD_HOST`,
`HOST_TENANT`) remain unconfigured by design; nothing forwards to a host until an operator binds
an authenticated service.

Post-deploy verification: re-run `npm run test:session` against the deployed URL with the real
secret, then `npx wrangler tail` for structured logs/traces (both enabled in config).
