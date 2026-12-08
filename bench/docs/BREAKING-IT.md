# Breaking it — chaos testing catalogue

What's actually runnable today, what needs tooling that wasn't available this session, and
the recipes for each. No `sudo` is used anywhere here (this workspace's floor rule) — every
technique below runs as a normal user, via Docker capabilities granted per-container in
`docker-compose.yml`, not host privilege.

## Tooling reality check (as of 2026-09-20)

| Tool | Status | Notes |
|---|---|---|
| `k6` | not installed, no `sudo` to install system-wide | can be fetched as a user-local static binary — not yet done |
| `spbench` | exists (`webfold-ai/spbench`) | Criterion+CodSpeed bridge — right tool for *function-level* microbenchmarks (pool acquire latency etc.), not HTTP/WS load |
| `patchbay` | **not found anywhere** — not a binary, not a repo, not a local dir | flagged for owner clarification; nothing built against this name |
| `wrk` / `hey` | not installed | same install-path option as k6 |
| `tc`/`netem` | not installed, needs `NET_ADMIN` (root-equivalent) | avoided entirely — see toxiproxy below |
| `toxiproxy` | wired in `docker-compose.yml` | userspace TCP proxy, no elevated privilege needed |
| `rustfs` | wired in `docker-compose.yml` | real S3-compatible target; webfold has no S3 client yet, so nothing exercises it end-to-end today |
| Docker | available, working | used for container-capacity tests below |

## What's runnable right now

### 1. Container capacity test (answers "how much can one Linux container do")

```sh
docker compose up -d webfold
docker update --cpus=1 --memory=512m webfold-bench-target
# Then hammer ws://127.0.0.1:9222 with whatever CDP client is available
# (Playwright/Puppeteer connectOverCDP, or a hand-rolled tokio-tungstenite client —
# the latter is the fallback given k6 isn't installed; not yet written).
```

Given no load-testing tool is installed, the concurrency ceiling under a `--cpus=1
--memory=512m` cap is an **open measurement**, not a result — this recipe is ready to run,
the actual numbers aren't in yet.

### 2. Network chaos via toxiproxy (latency, bandwidth, resets — no root)

```sh
docker compose up -d toxiproxy
# Register a proxy in front of webfold's CDP port:
curl -s http://127.0.0.1:8474/proxies -d '{
  "name": "webfold_cdp", "listen": "0.0.0.0:19222", "upstream": "webfold:9222"
}'
# Inject 200ms latency ± 50ms jitter — simulates a degraded network path:
curl -s http://127.0.0.1:8474/proxies/webfold_cdp/toxics -d '{
  "type": "latency", "attributes": {"latency": 200, "jitter": 50}
}'
# Inject a hard connection reset on 10% of connections:
curl -s http://127.0.0.1:8474/proxies/webfold_cdp/toxics -d '{
  "type": "reset_peer", "toxicity": 0.1
}'
```

Point any CDP client at `ws://127.0.0.1:19222` instead of `:9222` to test through the toxic
proxy. This is the closest available substitute for the blocked remote-vs-local latency
measurement (the build box's SSH was unavailable this session) — it's **synthetic** latency,
not real network RTT, and must be labeled as such in any report, per this workspace's rule
that synthetic numbers carry that label explicitly.

### 3. S3/rustfs chaos (once an S3 client exists)

**Currently blocked at the root**: webfold has no S3/Wasabi/rustfs client integration in its
source today (confirmed via `grep -rn "s3\|rustfs\|wasabi" bench/webfold/src` — no hits). The
`rustfs` service in `docker-compose.yml` is real and running, but there is nothing in
webfold that talks to it yet. Chaos-testing an integration that doesn't exist would produce
fabricated results — not done here. First deliverable to unblock this: a minimal upload path
for one asset kind (see the customer asset index (an internal planning document, not published)), then the same toxiproxy recipe above
(latency/reset toxics) applied to a proxy in front of `rustfs:9000` instead of webfold's CDP
port.

### 4. Process-kill resilience (fleet pool self-healing)

```sh
# With a fleet running (webfold-fleet demo 3 --port-base 9400 --binary /path/to/webfold):
kill -9 <one of the three instance PIDs>
# Expected: Pool's bookkeeping still holds a stale entry until the next acquire()/
# reap_idle() cycle touches it — the pool does NOT currently detect a killed child
# proactively (no health-check loop watches Instance.child).
```

**This was a real gap, found by writing this section, not by running the test**: `Pool`
tracked `busy`/`last_used` but never checked whether `Instance.child` was still alive. A
caller calling `acquire()` against a dead instance's address would get a connection refused,
not a graceful reroute. **Fixed** in `webfold-fleet/src/pool.rs::acquire` (2026-09-20) — it now checks
`Child::try_wait()` on each free candidate, evicts any that already exited, and only hands
back an address it just confirmed is alive. Compiles clean (`cargo check`/`cargo build
--release`, both verified). **UPDATE 2026-09-20**: `webfold-fleet` (now its own repo, extracted
from webfold — see that repo's README) no longer hardcodes `std::env::current_exe()`; `Pool`
takes an explicit `webfold_binary` (via `Pool::with_binary`, PATH-resolved `"webfold"` by
default via `Pool::new`), which was also the fix needed to make the extraction itself work
(a supervisor and the binary it supervises can't be the same self-invoked process once
they're separate crates). This incidentally makes the eviction path easier to reach from a
test too (inject a fake/short-lived binary path instead of needing the real `webfold` CLI) —
not yet written. **Still not observed executing the eviction branch under a real kill-9** —
that specific test is the remaining gap, not the injectability blocker described above (which
is now resolved). Real verification needs either that test or a CLI hook exercising
`acquire()` (`webfold-fleet demo` today only warms and reports stats, never calls `acquire`).

## Making it stronger — direct outcomes of this catalogue

1. ~~Add liveness check to `Pool::acquire()`~~ — code done and compiles; behavioral
   verification needs an injectable spawn command or a CLI `acquire` hook, neither built yet.
2. Get a load-testing tool onto this machine (user-local k6 binary, no `sudo` needed — just
   not done yet this session) to replace "open measurement" with real numbers in section 1.
3. Build the minimal S3 client integration so section 3 stops being blocked at the root.
4. Resolve SSH access to the build box (or get an equivalent remote host) to replace the
   toxiproxy-synthetic latency numbers with real measured RTT.
