# Inventory v3: catalog, federation, memory/ontology, telos, the agent, the wiki — and the knowledge factory

**Status:** read-only inventory, 2026-11-24. Supersedes v1 (42 webfold tools only) and extends v2 (conduit + API
surface). Every row is an `ls`/`rg` on the workspace at this moment; where a directory exists but is **empty**, that is
said rather than implied.

## 1. Conduit — the catalog layer, already built

`conduit` 0.1.0, *"Agent resource middleware: MCP federation, searchable HTTP tool registry, skill adapters, hooks, code
mode, and context aggregation"*:

```
a2a.rs agent_loop_dispatch.rs agent_skill/ artifact.rs bin/ capability.rs client.rs codemode.rs
federation.rs gated_queue.rs hcom.rs hooks/ hooks.rs lib.rs privacy.rs record_log.rs
task_bus_outbox/ task_bus.rs telos_gate.rs tool_registry.rs tools/
```

- `tool_registry.rs` — `HttpTool`, `CredentialBinding`, **`ToolCallReceipt`**, `register`, `set_credential`,
  **`set_tenant_credential`**, `remove_tenant_credential`, `credential_entries`, `with_max_response_bytes`.
- `bin/catalog_server.rs` — **36 `/v1/admin/*` routes** (`catalog`, `catalog/{id}`, `catalog/import`,
  `catalog/openapi`, `catalog/sources/apis-guru(/import)`, `credentials/{tenant}/{name}`, `credentials/probe`,
  `credentials/health`, `cli`, `cli/{id}`, `bundles`, `calls`, `memberships`) plus **`/mcp`** (`tools/list` at `:758`),
  `/oauth/callback`, `/metrics`, `/health`.
- `agent_skill/adapter/` — `addyosmani`, `ecc`, `hallmark`, `pocock`, `system_design_primer`.
- `telos_gate.rs` — the **telos** binding inside the tool path; `capability.rs`, `privacy.rs` — policy and redaction.
- `artifact.rs` — kleis kvlog storage; `hcom.rs`/`task_bus.rs`/`task_bus_outbox/`/`gated_queue.rs` — leased queue + bus.

## 2. webfold — 42 MCP tools, 7 binaries, a self-hostable data plane

`src/bin/webfold_mcp.rs:137 fn tools()` → 42 `webfold_*` tools, `call_tool` dispatch, asserted by
*tools_are_advertised_and_dispatched* (`src/bin/webfold_mcp/dataset.rs:758`).
Bins: `webfold_api`, `webfold_mcp`, `webfold_scanner`, `flaresolverr`, `bench`, `dev_search_bench`, `registry_bench`.
Data plane (`src/bin/webfold_api.rs:1`): *"Self-hostable data plane. Cloud billing/provisioning is not linked or
required."* — `/v1/crawl`, `/v1/search`.
Skills on disk: `webfold/skills/recent-source-brief/SKILL.md`.

## 3. webfold-saas-api — ~238 `/v1/*` references

computers **64**, bookmarks 31, osint 27, customers 18, datasets 16, web 11, watches 10, tags 9, indexes 9, workflows 8,
orgs 8, schedules 7, corpus 7, pii 6, files 6, collections 6, account 6, subscriptions 5, runs 5, **localization 5**,
crawls 5, triggers 4, ops 4, ocr 4 — plus the `{id}/run|stream|suspend|revoke|handback|audit|history|search|table`
detail routes.

**Computer use is already a first-class routed surface**, and **glossa is already wired in at `/v1/localization`.**

## 4. Glossa

Own crate, Apache-2.0, Rust: extract translatable strings, lockfile, translate through a configured provider, integrity
gate per translation, write locale catalogs. Bins `glossa` and `lingo`. Exposed at `/v1/localization`.

## 5. Peregrine agent — the runtime, not a tool

`peregrine-agent/crates`: `intent`, `margin`, `pi-ast`, `pi-builtins`, `pi-diff`, `pi-edit`, `pi-iso`, `pi-log`,
`pi-natives`, `pi-shell`, `pi-vcs`, `pi-vfs`, `pi-walker`, `ptyktos-harness`, `ptyktos-void`.
Sibling trees: `peregrine-ng`, `peregrine-sre-canonical`. The harness running this session (`peregrine-governance`,
`bind_task`, `worker_done`) is the same family.

## 6. Telos

- `conduit/src/telos_gate.rs` — the gate in the tool call path (implemented).
- `telos/transport` — present but effectively empty (8 KB, no `Cargo.toml`); the earlier `telos-fusion` build tree was
  a 23 GB cargo target, not source.

So telos exists as **a gate inside conduit** and as an aspiration elsewhere. Do not describe it as a subsystem.

## 7. Memory and ontology — split between a real store and empty stubs

| Path | State |
|---|---|
| **`iotadb-ontology-plan`** | real: iotadb's own README — *"One durable, content-addressed store: Redis-compatible rows, BM25 search with a query planner, an authzed-style relation graph, **and a planner over an ontology**"* — plus `iotadb-stem`, `iotadb-spell` siblings |
| `memoryfold/` | real: `guardfold`, `modelfold` |
| `domain-ontologies/`, `au-opendata-ontology/`, `memorybench/`, `agentvfs-memory-reference/`, `bench-agent-memory/`, `ptyktos/`, `telos/` | **empty stubs** (4–8 KB, no Cargo.toml) — names without implementations in this workspace |
| `.cache/.ptyktos/ontology/chunks` (15.2 GB cited in the root AGENTS.md) | **not present at that path now** — the corpus is not where the doc says it is |

That last row matters: a 15 GB ontology corpus that the rules file points at and that no longer exists is exactly the
kind of thing that makes an inventory useless.

## 8. The wiki: lexigraph

`lexigraph-docs` — two crates, `lexigraph-docs-island-toggle` and `lexigraph-docs-worker`. The worker directory carries
only a `Cargo.lock` in this checkout, so the wiki's worker source is not in the tree I can see; the island toggle is
the only piece with code. **State: partially visible, not a working system as checked out.**

## 9. The knowledge factory (LangChain, Harrison Chase, 2026-11-21) — mapped onto what we have

The post's structure, and where each piece already sits:

| Knowledge factory piece | Their definition | Ours |
|---|---|---|
| **Skills** (procedural) | how to do work the company's way; instructions, scripts | `webfold/skills/*/SKILL.md`, conduit `agent_skill/adapter/` (addyosmani, ecc, hallmark, pocock, system_design_primer) |
| **Domain knowledge** (semantic) | facts, definitions, policies that don't go stale | the ontology: `iotadb-ontology-plan`'s ontology planner + relation graph; `memoryfold` |
| **Data access guidance** | which source, where the data lives, how to query it | **conduit's catalog** — `catalog/openapi`, `catalog/sources/apis-guru` import, `HttpTool` entries with credential bindings |
| **Flag missing/wrong knowledge** | a tool agents call while working | *missing*: conduit has `record_log.rs`, `hooks/`, `task_bus` but no `report_gap` tool |
| **Curator agent on a cadence** | background agent with raw sources + traces + flags; fixes the knowledge | *missing as a lane*: peregrine-agent + caretaker can run it, nothing defines it |
| **Storage** | GitHub skills, OKF in Context Hub, knowledge graph in Neo4j — "least important" | skills in git (have), kleis kvlog artifacts (have), iotadb ontology (have) |

The two missing pieces are therefore **a `report_gap` tool and a curator lane**, and both are small: the tool is one
`HttpTool` registration plus a receipt; the curator is a scheduled peregrine/caretaker job whose inputs are the flags,
the traces and the skills directory.

The post's other load-bearing claim, worth keeping: *agents are good at flagging what is wrong and bad at maintaining
the knowledge* — so the curator, not the consumer, owns the write. That is a policy we can implement per row in
conduit (`capability.rs`) rather than a convention.

## 10. What the corrected plan is now

1. **Register** webfold's 42 tools into conduit's `ToolRegistry` as `HttpTool` rows (credential binding only where a
   provider key exists). No new registry.
2. **Public filtered catalog view** (edition + resolvability) on top of conduit's existing catalog server, in the shape
   `lib/services.ts` already parses; the GUI `/services` page then has data.
3. **Federate** `webfold-mcp` from conduit `/mcp` — three MCP surfaces would be a defect, two already exist.
4. **Skills** listing from `skills/*/SKILL.md` front matter plus conduit's five adapters.
5. **`report_gap`** tool + **curator lane**: the knowledge factory's two missing pieces, both small, and both useless
   without 1–4 because the flags have nowhere to point.
6. **Ontology**: treat `iotadb-ontology-plan` as the home of semantic knowledge (planner + relation graph), and fix the
   AGENTS.md pointer to the 15 GB corpus, which currently points at nothing.
7. **Telos**: it is `telos_gate.rs` in conduit. Anything larger is unnamed aspiration; do not budget for it.
8. **Glossa**: decide catalog tool vs CLI-only; if catalog, it is one `HttpTool` row pointing at `/v1/localization`.
