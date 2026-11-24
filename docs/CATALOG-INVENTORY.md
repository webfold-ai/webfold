# Inventory: what already exists for the tool catalog, MCP surface, federated sources and skills

**Status:** read-only inventory, 2026-11-24, against `webfold`, `webfold-saas-api` and `webfold-webgui` at the pinned
worktrees. Every row below was produced by `rg` in those trees, so it is checkable; nothing here is from memory.

The point of this file: the conduit work must not invent a catalog, an MCP surface, a source registry or a skills
loader. Three of those four exist, and the fourth (skills) exists as a directory and as a GUI contract but has no
endpoint.

## 1. The tool catalog already exists — 42 tools, one function

`src/bin/webfold_mcp.rs:137` — `fn tools() -> Value` returns the MCP `tools/list` array. It is the catalog today.

```
webfold_batch          webfold_index_search     webfold_serp_normalize
webfold_capture        webfold_index_stats      webfold_service_status
webfold_cdp_start      webfold_index_update     webfold_service_stop
webfold_chunk          webfold_links            webfold_social_crawl
webfold_crawl          webfold_login            webfold_social_platforms
webfold_engine         webfold_osint_*          webfold_social_read
webfold_fetch          webfold_pdf              webfold_social_search
webfold_fetch_json     webfold_proxy_start      webfold_totp
webfold_flaresolverr_start  webfold_scrape      webfold_view
webfold_folder_search  webfold_search           webfold_warc
webfold_harness_fetch  webfold_search_json      webfold_warc_dump
webfold_headless       webfold_serp_normalize   webfold_workflow
webfold_index          webfold_index_crawl      webfold_index_file
webfold_index_file_search  webfold_index_ingest_json    webfold_index_map
webfold_index_prune
```

- Dispatch: `call_tool` (same file), with `capture_tool` / `search_tool` / `show_tool` / `crawl_tool` in
  `src/bin/webfold_mcp/{capture,dataset}.rs`.
- Tests already assert the catalogue and dispatch together: `src/bin/webfold_mcp/dataset.rs:758`
  *"tools_are_advertised_and_dispatched"*, and `capture.rs:470` checks `tools()` exposes `webfold_capture`.
- Shipped: the release tarball carries `webfold-mcp`, `webfold-mcp.socket`, `webfold-mcp@.service`
  (`webfold-v0.2.0-x86_64-unknown-linux-gnu.tar.gz`).

**So the catalog is not a new artefact.** What is missing is the same list as *data*, so the GUI, the API and the MCP
server read one source instead of three.

## 2. The self-hostable data plane exists and is explicitly edition-pure

`src/bin/webfold_api.rs:1` — *"Self-hostable data plane. Cloud billing/provisioning is not linked or required."*
Routes it already serves: `/v1/crawl`, `/v1/search` (via `webfold::router`). That is the natural home for `GET /v1/tools`
— and its comment is the edition split already implemented as a boundary rather than a documentation promise.

## 3. Federated sources: the dataset plane is the federation, and it is real

`src/dataset/` — `mod.rs`, `search.rs`, `store.rs`, `record.rs`, `url.rs`, `markup.rs`, `schema_org*`:
schema.org/Dataset records, a store, URL resolution and federated search. Bench: `src/bin/registry_bench.rs`.
MCP tools over it: `dataset.rs:60 search_tool`, `:84 show_tool`, `:220 crawl_tool`.

This is where "federating" genuinely lives today (federated **sources**), and it is the model to copy for federating
*anything else*: a record type, a store, per-source adapters, and a query that fans out and merges.

## 4. Skills: one on disk, a GUI contract, no endpoint

- `webfold/skills/recent-source-brief/SKILL.md` — one skill, in the layout the agent skills ecosystem uses
  (`SKILL.md` + front matter).
- The GUI already asks for them: `web/src/routes/(app)/services/+page.svelte:53-55` loads
  `getSnapshot('catalog')`, `getSnapshot('skills')`, `getSnapshot('models')`, and `web/src/lib/services.ts` parses
  `{name, description}` per skill and `{id, name, description, provider, category, price_micros}` per catalog tool.

So the GUI was built against the contract; the API side is what does not answer. `skills/` on disk is the seed of the
list.

## 5. Where the duplication is

`webfold-saas-api` mentions MCP in `main.rs`, `osint.rs`, `arxiv_fetch.rs`, `warmer.rs` — i.e. the SaaS plane
re-declares tool-ish surfaces instead of consuming the one catalog. That is the thing the conduit removes: one
catalog, three readers (MCP server, `/v1/*` API, GUI), zero re-declarations.

## 6. What was *not* found (and therefore must not be assumed)

| Term | Hits in webfold / saas-api / webgui | Reading |
|---|---|---|
| `\bARD\b` | **0 / 0 / 0** | no such identifier in the code; if an "ARD" design exists it is outside these trees — do not build on a memory of it |
| `OKL` | 0 in `src`/`docs` (3 fixture hits) | same |
| `federat*` | webfold 21 files (dataset plane), 0 elsewhere | the only federation in code is **source** federation |
| `conduit` | 1 comment in webfold, 0 elsewhere | the name is new; the concept is the catalog |

This matters because the alternative is inventing three subsystems under names nobody can find later. If ARD/OKL are
real designs, they live somewhere I could not see and should be linked into this file before the conduit sequence runs.

## 7. What this changes in the conduit sequence

| Conduit step | Becomes |
|---|---|
| 1. catalog file + loader | **move `tools()`'s 42 rows into `tools/catalog.json`, keep `fn tools()` as the generated view** — no new definitions, and the existing `tools_are_advertised_and_dispatched` test keeps them honest |
| 2. `GET /v1/tools` | add to the **existing** self-hostable data plane (`src/bin/webfold_api.rs`), filtered by edition and resolvability; shape it to the contract the GUI already parses |
| 3. resolve/execute/meter | sits in front of the existing `call_tool` dispatch, not beside it |
| 4. MCP wiring | becomes "MCP server reads the same catalog" — it already *is* the catalog today |
| 5. GUI | `/services` already parses catalog + skills; it needs the endpoint, then state per row (`ready` / `needs_key` / `tier-excluded`) |
| 6. skills endpoint | list `skills/*/SKILL.md`, name + description from front matter — that is the whole contract the GUI asks for |

The correction to my earlier design is one line: **the catalog was never missing, it was unstructured.** The work is
extraction and one endpoint, not construction.
