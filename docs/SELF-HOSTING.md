# Self-hosted search and crawl

`webfold-api` is the standalone data plane in **this repository**. Runtime dependencies:
webfold, iotaDB, and outbound HTTPS for web search/crawling. It does not call the SaaS
API, a billing service, identity provider, or provisioning control plane. No SearXNG
sidecar or purchased provider key is required. Internet indexes can still block or fail;
the response reports those outcomes. This is not a claim of parity with every hosted API route.

## Build

The source-release boundary checkpoint is [PUBLIC-SOURCE-RELEASE.md](PUBLIC-SOURCE-RELEASE.md).
Its candidate gates are **unrun**; the older verification report is historical evidence,
not acceptance of current dependencies or binaries. Source access is still gated by the
private Webfold/iotaDB repositories. No SaaS account is required by the runtime.

```sh
cargo build --locked --release --no-default-features --features native,secrets,osint --bin webfold-api
```

The Rust toolchain and access to the manifest's pinned Git dependencies are build-time
requirements. No cloud account is needed at runtime. Native fetching uses the existing
transport client and its SSRF/robots policy. The current library requires `secrets,osint`
alongside `native` because CDP/corpus modules reference their local types; these build
features do not enable SaaS calls, load tenant keys, or configure OSINT collection. The
standalone API exposes neither surface. `native` alone currently fails compilation; the
command above is the verified supported feature set and excludes `view`.

Build the authoritative store separately:

```sh
git clone https://github.com/webfold-ai/iotadb.git
cd iotadb
git checkout e43484fc8d61b5b208fc1081e2b70c3e4d39ab57
cargo build --locked --release -p iotadb-server
```

This source declares the HTTP posting/BM25 face, RESP journal and local key authentication.
The commands in this section have not been re-run at this pin. The package builds
`iotadb-server` and `iotadb-mint-key`. Do not substitute an older RESP-only server:
search and crawl require the posting face too. Do not infer durability of every iotaDB
face from the posting/RESP verification report.

## Start on one host

```sh
umask 077
mkdir -p "$HOME/.local/share/iotadb-webfold" "$HOME/.config/iotadb-webfold"
# Before the first server start; Kleis holds an exclusive lock while the server runs.
# Creates a new 0600 key file, never overwrites it, and never prints the key.
/path/to/iotadb/target/release/iotadb-mint-key \
  "$HOME/.local/share/iotadb-webfold/kleis" selfhost webfold \
  "$HOME/.config/iotadb-webfold/client.key"
IOTADB_DATA_DIR="$HOME/.local/share/iotadb-webfold" \
IOTADB_KLEIS_DIR="$HOME/.local/share/iotadb-webfold/kleis" \
IOTADB_AUTH_TENANT=selfhost IOTADB_BIND=127.0.0.1 \
  /path/to/iotadb/target/release/iotadb-server 8081 6379 5433
```

In another terminal, using the binary built from this repository:

```sh
export IOTADB_HTTP_ADDR=127.0.0.1:8081
export IOTADB_RESP_ADDR=127.0.0.1:6379
export IOTADB_KEY_FILE="$HOME/.config/iotadb-webfold/client.key"
export WEBFOLD_API_TOKEN="$(openssl rand -hex 32)"
export WEBFOLD_SCOPE=selfhost
export WEBFOLD_LISTEN=127.0.0.1:8080
./target/release/webfold-api
```

Save the token securely before restarting. Startup refuses missing store addresses,
unavailable storage, or a bearer token shorter than 32 bytes. `/health` is liveness;
`/ready` checks both store faces. Neither returns configuration or credentials.

Current iotaDB requires local Kleis keys with `iotadb:access` scope on HTTP, RESP and
PG; these are operator-minted credentials, not SaaS accounts. Both Webfold clients read
`IOTADB_KEY_FILE`, refuse unreadable configured files and send the key on each connection.
Keep authentication enabled and firewall **all store ports** to trusted clients; do not
publish them on the Internet. Put the webfold
listener behind TLS and an ingress/body/rate-limit policy when exposing it remotely.
The built-in HTTP/1.1 server caps requests at 8 MiB, headers at 32 KiB, connections at 64,
request reads at 10 seconds and handlers at 125 seconds; it does not accept chunked bodies.
A deployment service example is [deploy/webfold-api.service](../deploy/webfold-api.service).

## API

```sh
curl --fail http://127.0.0.1:8080/ready
curl --fail http://127.0.0.1:8080/v1/crawl \
  -H "Authorization: Bearer $WEBFOLD_API_TOKEN" -H 'Content-Type: application/json' \
  -d '{"url":"https://example.com","max_pages":1,"max_depth":0}'
curl --fail http://127.0.0.1:8080/v1/search \
  -H "Authorization: Bearer $WEBFOLD_API_TOKEN" -H 'Content-Type: application/json' \
  -d '{"q":"example domain","n":10}'
```

- **Crawl:** same-origin, max 100 pages/depth 4, 10-second per-page deadline and a
  120-second crawl deadline. Native fetching enforces destination checks and robots policy.
  Failed pages are returned explicitly. The returned `indexed` count is acknowledged by
  iotaDB, not an in-memory fallback. A store failure never claims those pages were saved.
- **Search:** scope-private durable cache, the scope's crawled corpus, then concurrent
  native providers. Results carry provider diagnostics. Empty corpus is distinct from
  unreachable storage (503). Corpus hits and independent native-family votes participate
  in the same fusion; repeated copies from one voter do not increase its weight.
  Each voter contributes `weight / (rank + 1)`, so raw BM25 and flat external scores
  cannot bury one another solely because their units differ.
- `q` is 1–512 bytes; `n` is clamped to 1–50. Crawl accepts HTTP(S) URLs without credentials.
- Scope is **trusted startup configuration**, not a request parameter. Changing
  `WEBFOLD_SCOPE` selects another corpus/cache namespace. For multi-user embedding,
  authenticate first and derive scope server-side; never accept an arbitrary body scope.
- `scope`, `external`, and other unknown request fields are rejected. The standalone
  API does not load SaaS tenant keys or accept an agent's self-issued approval.

Optional operator configuration:

```sh
export WEBFOLD_SEARCH_ENGINES=wikipedia,hn,crossref,openalex,arxiv,duckduckgo,bing
export WEBFOLD_SEARCH_FAMILY_WEIGHTS=crossref=1.2,openalex=0.8,webfold-index=1.2
```

An empty engine list is corpus-only. Weights must be positive and finite; unspecified
families weigh 1.0. `webfold-index` sets the corpus voter's weight. Family agreement
is linear, not squared; the leading result gets the family weight, lower ranks get
its reciprocal-rank fraction. Native results are cached
for six hours in RESP with an explicit expiry envelope; query, count, scope, engine
configuration and weights participate in the cache key. Crawls are searchable immediately
because the live corpus is consulted even on a native-cache hit. Cache failures are
reported as warnings; posting-store failures refuse the search.

## Optional platform integration

Default Webfold builds do not link `webfold-auth`. Local key files, browser credentials,
Kleis secrets/TOTP, native search, CLI, MCP and the standalone API remain available.
To retain the existing platform device login and explicitly opted-in usage/session push:

```sh
cargo build --locked --release --features platform-auth --bin webfold
./target/release/webfold auth status --json
```

Only this opt-in enables `auth`, `sync` and `push`; other commands never require login.
Sync is still off until explicitly enabled, and `push` is still dry-run without `--send`.
`--workspace` builds the auth workspace member too; a feature flag does **not** remove
optional Git sources from dependency resolution or make a private source anonymous.

## Ownership boundary

| Core `webfold` | Hosted `webfold-saas-api` |
|---|---|
| RESP/posting clients, scoped posting index, crawl/extraction | Billing, subscriptions, quotas, hosted metering |
| Native meta-search, family weights, fusion, tier executor | Cloud accounts/auth, provisioning and hosted deployment |
| Standalone authenticated fixed-scope search/crawl HTTP API | Tenant credential storage, opt-in and signed per-query approval |

The hosted wrapper delegates index/ranking/tier execution to core. It may pass approved
private results to fusion, but those are never copied into the core's public operator
writeback results. Reusable mechanisms stay core; SaaS policy stays hosted.

## Durability, upgrades and verification

Back up iotaDB's data directory with its supported backup procedure. Preserve that directory
or the existing named volume during upgrades: renaming a service or a volume does **not**
migrate data. Never enable `IOTADB_EPHEMERAL=1` for durable service. Cache TTLs do not delete
the crawled corpus. Keep both binaries pinned and test restoration before upgrading.

```sh
IOTADB_SERVER_BIN=/path/to/iotadb-server \
  cargo test --locked --lib search::service -- --include-ignored
```

This exercises the real posting and RESP faces, scope separation, auth rejection, cache
behavior, SIGKILL/reopen recovery, and a RAM-only negative control. A source mutation that
removes index scope separation must fail `live_selfhost_survives_sigkill_and_separates_scopes`.
No relevance or latency superiority over other metasearch products is claimed here.
See the [verification report](SELF-HOSTING-VERIFICATION.md) for pinned identities,
measured test/baseline counts, negative controls, the native smoke, and outstanding release gates.
