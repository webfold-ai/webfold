# memory-h2h

Head-to-head harness for "crawl -> archive -> search" and "screenshot memory" systems behind ONE adapter trait
(`Backend`: `index` / `open` / `query`; build time, boot time and first-query time are reported separately, plus
on-disk size and optional hierarchical hits).

Stage 1 (this branch): baselines for upstream **memvid-core 2.0.140**, **maw 1.0.5** and **screenshot-memory @eadac9c**.
Stage 2 plugs the iotaDB posting BM25, the iotaDB/memoryfold hybrid, the `.seed` boot-image index and a PageIndex-style
tree into the same trait, corpus and metrics.

Rules: three columns (quality, speed, baseline) on the same held-out data; SYNTHETIC data is labelled; held-out is
split by site; every metric has a negative control (`control-random`, `control-reversed`); timings are >= 3 runs.
Raw snapshots and the upstream installs are gitignored; `bench/scripts/fetch.sh` + `data/MANIFEST.sha256` reproduce them.

## The workspace scope (why every run carries one)

An index is a WORKSPACE object, not a personal one: the product's tenant is the personal account string or
`org:<n>` (`webfold-saas-api` `src/authz.rs`, `Workspace::key`). Two workspaces never share an index, so the harness
carries the scope from the CLI (`--workspace`, default `personal`) through the `Backend` trait into the store:

- **iotaDB posting**: the table IS the workspace's table - `{base}-t-{suffix}`, with the suffix the first 16 hex
  characters of `sha256("bench/webfold/index-scope/v1\0" + key)`. That is the product's own derivation
  (`webfold-saas-api` `src/index.rs::for_tenant`); the key never appears in the table name. The unit test in
  `src/backend.rs` pins the expected strings, so the two cannot drift apart silently.
- **memvid-core / maw / screenshot-memory**: single-tenant local artifacts. Their scope is RECORDED, NOT ENFORCED,
  and each says so in its notes - a result never reads as a multi-user guarantee it is not.

`memory-h2h isolate` is the negative control for the scope: two workspaces, ONE server, two tables, and the cross-hits
must be zero. A harness that quietly dropped the scope fails it.

## The pin

The iotaDB arm runs against a real `iotadb-server` built from a pinned `webfold-ai/iotadb` commit. `bench/scripts/build_iotadb.sh`
(local lane) and `bench/scripts/build_iotadb_box.sh` (build box) both write `bin/iotadb-server.pin` = `<source sha> <binary
sha256>`; `bench/scripts/run_all.sh` refuses to run without a pin that matches `IOTADB_SHA`, and the harness refuses a binary
whose sha256 differs from the pin.
