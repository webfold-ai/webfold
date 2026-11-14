# Production deployment

Blocked on Cloudflare authentication on this host — `wrangler whoami` reports no valid token and
no `CLOUDFLARE_API_TOKEN` exists in the environment. Deployment is therefore staged, not executed.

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
