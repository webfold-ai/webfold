# Inventory, corrected: the tool surface is conduit + webfold + the API, not 42 tools

**Status:** read-only inventory, 2026-11-24, v2. This supersedes the narrow first pass (`docs/CATALOG-INVENTORY.md`),
which counted only `webfold`'s MCP tools and therefore missed the layer that exists specifically to hold them.

## 1. Conduit already exists, and it is the catalog layer

`conduit` (crate `conduit` 0.1.0, "Agent resource middleware: MCP federation, searchable HTTP tool registry, skill
adapters, hooks, code mode, and context aggregation") — `src/` at the time of writing:

```
a2a.rs  agent_loop_dispatch.rs  agent_skill/  artifact.rs  bin/  capability.rs  client.rs
codemode.rs  federation.rs  gated_queue.rs  hcom.rs  hooks/  hooks.rs  lib.rs  privacy.rs
record_log.rs  task_bus_outbox/  task_bus.rs  telos_gate.rs  tool_registry.rs  tools/
```

| Capability | Module | What it already does |
|---|---|---|
| Local MCP tools over stdio | `federation.rs`, `client.rs` | federates MCP servers into one surface |
| **HTTP tool registry** | `tool_registry.rs` | `HttpTool`, `CredentialBinding`, `ToolCallReceipt`; `register`, `set_credential`, **`set_tenant_credential`**, `remove_tenant_credential`, `credential_entries`, `with_max_response_bytes` |
| **Hosted catalog server** | `bin/catalog_server.rs` | **36 `/v1/admin/*` routes** — `catalog`, `catalog/{id}`, `catalog/import`, `catalog/openapi`, `catalog/sources/apis-guru(/import)`, `credentials/{tenant}/{name}`, `credentials/probe`, `credentials/health`, `cli`, `cli/{id}`, `bundles`, `calls`, `memberships` — plus **`/mcp`** (with `tools/list` at `:758`), `/oauth/callback`, `/metrics`, `/health` |
| Skill adapters | `agent_skill/` | `addyosmani`, `ecc`, `hallmark`, `pocock`, `system_design_primer` |
| Code mode | `codemode.rs` | TypeScript code mode over a tool catalog |
| Hooks / audit / redaction | `hooks.rs`, `hooks/` | caller-side hooks, audit records |
| Artifacts | `artifact.rs` | kleis kvlog storage |
| Task bus | `hcom.rs`, `task_bus.rs`, `task_bus_outbox/`, `gated_queue.rs` | leased queue + bus events over sangdb-log |
| Agent-to-agent | `a2a.rs` | A2A surface |
| Policy | `telos_gate.rs`, `capability.rs`, `privacy.rs` | gate + capability + redaction |

**This is the correction that matters:** per-tenant credentials, call receipts, catalog import from OpenAPI/apis.guru,
MCP federation and a `/mcp` endpoint all already exist in `conduit`. The earlier `docs/conduit.md` design proposed
building them. It should instead *register webfold's tools into this registry and surface this catalog in the GUI*.

## 2. webfold: 42 MCP tools, 8 binaries, a data plane

- `src/bin/webfold_mcp.rs:137` `fn tools()` — 42 `webfold_*` tools, dispatched by `call_tool`, asserted by
  `tools_are_advertised_and_dispatched` (`src/bin/webfold_mcp/dataset.rs:758`).
- Binaries: `webfold_api`, `webfold_mcp`, `webfold_scanner`, `flaresolverr`, `bench`, `dev_search_bench`,
  `registry_bench`.
- Self-hostable data plane (`src/bin/webfold_api.rs`): `/v1/crawl`, `/v1/search`.

## 3. webfold-saas-api: the real surface is ~238 `/v1/*` references

Top resource groups by reference count, which is a proxy for surface size:

| refs | group | | refs | group |
|---|---|---|---|---|
| 64 | `/v1/computers` | | 8 | `/v1/workflows` |
| 31 | `/v1/bookmarks` | | 8 | `/v1/orgs` |
| 27 | `/v1/osint` | | 7 | `/v1/schedules` |
| 18 | `/v1/customers` | | 7 | `/v1/corpus` |
| 16 | `/v1/datasets` | | 6 | `/v1/pii` |
| 11 | `/v1/web` | | 6 | `/v1/files` |
| 10 | `/v1/watches` | | 6 | `/v1/collections` |
| 9 | `/v1/tags` | | 6 | `/v1/account` |
| 9 | `/v1/indexes` | | 5 | `/v1/subscriptions`, `/v1/runs`, **`/v1/localization`**, `/v1/crawls` |

Plus `/v1/ocr`, `/v1/ops`, `/v1/triggers`, and the account/detail routes (`/v1/{id}/run`, `/stream`, `/suspend`,
`/revoke`, `/handback`, `/agent/guard`, `/agent/resume`, `/catalogue/extract`, …).

Two of these are things the earlier inventory missed entirely:

- **`/v1/computers`** — computer use is already a routed, first-class surface (64 references).
- **`/v1/localization`** — **glossa is already wired into the API**, not a side project.

## 4. Glossa

`glossa` is its own crate (Apache-2.0, Rust): extract translatable strings, keep them in a lockfile, translate missing
entries through a configured provider, check each translation with an integrity gate, write locale catalogs. Two
binaries, `glossa` and `lingo`. It surfaces in the API at `/v1/localization`.

It is a **product**, not a catalog tool — but its operations (extract, translate, gate, write) are exactly what a
catalog entry is for once you want an agent to run them. Decision needed: register glossa as a conduit *tool* (so
agents can localize a repo through the same surface as scrape/search), or leave it CLI-only and do not list it.

## 5. GUI

`webfold-webgui/web/src/routes` — **30 `+page.svelte` pages**, and the app shell already parses `catalog`, `skills` and
`models` snapshots (`(app)/services/+page.svelte:53-55`, `lib/services.ts`).

## 6. What the corrected plan is

| Before (narrow) | Now |
|---|---|
| "build a catalog" | **register into `conduit`'s `ToolRegistry`** — `HttpTool` + `CredentialBinding` + tenant credentials already exist |
| "one endpoint on the webfold data plane" | conduit's `catalog_server` already serves the admin catalog and `/mcp`; the missing piece is the **public, filtered** view the GUI reads (edition + what the caller can resolve) |
| "MCP server reads the catalog" | there are **two** MCP surfaces — `webfold-mcp` (42 tools) and conduit's `/mcp`; conduit's `/mcp` should federate `webfold-mcp`, not reimplement it |
| tools = 42 | tools = 42 webfold + the API resource operations worth exposing + skills (5 adapters) + glossa (if adopted) |
| forgot computer use | `/v1/computers` is already a surface; it is the natural first *paid* catalog entry |

## 7. Still not found

`ARD` and `OKL`: zero hits in `webfold`, `webfold-saas-api`, `webfold-webgui`, and no matching crate in the workspace
listing. If they are real designs they live in a tree I have not opened; link them here before anything is built on
the names.
