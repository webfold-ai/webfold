# iotaDB h2h harness skeleton: shared run, per-task system trait, per-task corpus

Status: design memo; not an implementation. Follows Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4` and the cross-task alignment memo at `reports/au-and-code-search-shared-substrate-memo.md`. This memo specifies the harness skeleton, the system trait, the per-task system implementations, the per-task corpus loaders, and the negative-control test helper. The skeleton is the shared surface; the two task families each contribute one trait implementation and one corpus loader. No new code is written in this commit; the memo is the design.

## 0. The shape, in one sentence

`webfold-dag/eval/iotadb-h2h/` is a Rust crate with one binary (`h2h`), one library entry point, a `System` trait that the per-task implementations implement, a `Corpus` trait that the per-task corpus loaders implement, a `QuerySet` type shared across tasks, the four-column metrics, the JSON-per-system-per-query writer, and the negative-control test helper.

The binary takes `--task {au | code}` and runs the harness for that task. The same binary, the same trait, the same metrics, the same report layout. The per-task part is one trait implementation and one corpus loader.

## 1. The crate layout

```
webfold-dag/eval/iotadb-h2h/
├── Cargo.toml
├── src/
│   ├── lib.rs                  # re-exports the public surface
│   ├── main.rs                 # the binary entry; --task {au | code}
│   ├── system.rs               # the System trait + the per-query dispatch
│   ├── corpus.rs               # the Corpus trait + the freeze manifest reader
│   ├── query.rs                # the QuerySet type (50 queries, train/heldout, gold/partial ids)
│   ├── metrics.rs              # nDCG@10, recall@50, p50/p95, verifiable
│   ├── runner.rs               # the loop: load → warm → repeat → compute
│   ├── json_out.rs             # one JSON per system per query, SHA-256 the union
│   ├── report.rs               # the nine-section report layout
│   ├── negative_control.rs     # the deliberately-wrong scoring function
│   ├── tasks/
│   │   ├── mod.rs
│   │   ├── au.rs               # the AU metadata task: System impl + Corpus impl
│   │   └── code.rs             # the code-search task: System impl + Corpus impl
│   └── systems/
│       ├── mod.rs
│       ├── webfold_au.rs       # the Webfold AU metadata System impl
│       ├── firecrawl_au.rs     # the Firecrawl AU metadata System impl
│       ├── exa_au.rs           # the Exa AU metadata System impl
│       ├── webfold_code.rs     # the Webfold code-search System impl
│       ├── firecrawl_code.rs   # the Firecrawl code-search System impl
│       └── exa_code.rs        # the Exa code-search System impl
└── tests/
    └── negative_control.rs     # the CI test (deliberately-wrong → red; right → green)
```

The `tasks/au.rs` and `tasks/code.rs` modules are the only files that are task-specific. The rest is shared.

## 2. The shared types

### 2.1 `System` trait (in `system.rs`)

```rust
pub trait System: Send + Sync {
    /// Stable, lowercase, and unique across systems in the report.
    fn name(&self) -> &'static str;
    /// Build the system on the frozen snapshot. The system is allowed to do one
    /// initial pass to load or warm caches. Errors here are fatal; the harness
    /// does not retry.
    fn build(&mut self, corpus: &dyn Corpus) -> Result<(), BuildError>;
    /// Run one query, returning the top-K (id, score) pairs, the latency, and a
    /// flag for "the answer is computable from the frozen snapshot alone"
    /// (Webfold is true; Firecrawl and Exa are false).
    fn query(
        &self,
        q: &Query,
        k: usize,
    ) -> Result<SystemResponse, QueryError>;
}

pub struct SystemResponse {
    pub top_k: Vec<(NodeId, f32)>,
    pub latency_ms: f64,
    pub verifiable: bool,
    /// Optional system-specific fields (e.g. Exa's request id).
    pub extras: BTreeMap<String, String>,
}
```

The trait is the contract: the harness calls `build` once, then `query` for each of the 50 queries, dropping the first 5 calls per query as warm-up. The latency is wall-clock from the harness's perspective, not the system's internal forward-pass time, because the task description's `p50 / p95` is the harness round-trip, not the model forward pass.

### 2.2 `Corpus` trait (in `corpus.rs`)

```rust
pub trait Corpus: Send + Sync {
    /// The corpus id (e.g. `iotadb-code-search-corpus-2026-10-10-v1`).
    fn id(&self) -> &str;
    /// The number of records in the snapshot.
    fn size(&self) -> usize;
    /// The number of unique rights holders.
    fn rights_holders(&self) -> usize;
    /// The SHA-256 of the freeze manifest.
    fn manifest_sha256(&self) -> &str;
    /// The per-system read accessor: a record's metadata by NodeId.
    fn record(&self, id: NodeId) -> Option<Record>;
    /// The list of every NodeId, sorted.
    fn ids(&self) -> Vec<NodeId>;
}

pub struct Record {
    pub id: NodeId,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub license_id: String,
    pub archive_ref: ArchiveRef,
    /// Task-specific extras. The AU metadata's `Record` adds `organisation` and
    /// `resource_count`; the code-search's `Record` adds `swhid`, `path`, and `kind`.
    pub extras: BTreeMap<String, String>,
}
```

The trait is the read side of the freeze. The harness uses it to compute the `verifiable` flag (Webfold is verifiable if the system returns records that are in the corpus; Firecrawl and Exa are not), to look up the gold / partial ids in the query set, and to record the per-query output.

### 2.3 `QuerySet` type (in `query.rs`)

```rust
pub struct QuerySet {
    pub id: String,
    pub split: Split, // Train | Heldout
    pub queries: Vec<Query>,
}

pub struct Query {
    pub id: String,                  // e.g. "au-sa-001" or "code-search-001"
    pub text: String,
    pub kind: QueryKind,             // FindFunction | FindFile | FindImport | FindLicense | FindRecentChange | FindBlob
    pub target: TargetRef,           // NodeId, SWHID, path; task-specific
    pub judgment: Judgment,          // Relevant | Partial | NotRelevant | Unsure
    pub rationale: String,          // one-line assessor note
    pub assessor_id: u32,
    pub assessed_at_utc: String,
    pub reviewer_id: u32,
    pub reviewed_at_utc: String,
    pub adjudicated_at_utc: String,
    pub gold_ids: Vec<NodeId>,
    pub partial_ids: Vec<NodeId>,
}
```

The `QuerySet` is loaded from a single JSONL file in the freeze directory. The heldout half's `gold_ids` is held back from the harness until the run is logged; the runner reads the `gold_ids` after the run is complete, so the harness cannot learn the gold. The training half is loaded with the gold; it is used for the row-face / edge-face micro-benchmarks, not the h2h columns.

## 3. The four-column metrics (in `metrics.rs`)

```rust
pub fn ndcg_at_k(rank: &[NodeId], gold: &[NodeId], partial: &[NodeId], k: usize) -> f64;
pub fn recall_at_k(rank: &[NodeId], gold: &[NodeId], k: usize) -> f64;
pub fn p50_p95(latencies_ms: &[f64]) -> (f64, f64);
pub fn verifiable_rate(responses: &[SystemResponse], corpus: &dyn Corpus) -> f64;
```

The metrics take a `rank: &[NodeId]` (the system's top-K, in order) and the gold / partial sets, and return the metric value. The harness calls them after the run is complete. The four columns are reported per-system, per-query, and as the aggregate (mean over 50 queries for nDCG and recall, median / 95th-percentile for latency, and the rate for verifiability).

The metrics are pure functions, with no I/O, so the test surface is small: the `negative_control` test runs the harness with `score = 0.0` (which makes every candidate equally bad) and asserts that `nDCG@10` is below the heldout median. The same test with the right scoring function asserts that `nDCG@10` is above the heldout median. The two assertions are the negative and positive control.

## 4. The runner (in `runner.rs`)

```rust
pub fn run(
    corpus: &dyn Corpus,
    queries: &QuerySet,
    systems: &[Box<dyn System>],
    k: usize,
    repeats: usize,
    warmup: usize,
) -> RunResult;
```

The runner:

1. Calls `system.build(corpus)` on every system.
2. For every query, for every system, calls `system.query(q, k)` `warmup + repeats` times, dropping the first `warmup` calls as warm-up and recording the latency of the rest.
3. Computes the per-query, per-system `nDCG@k`, `recall@k`, `p50`, `p95`, and the `verifiable` flag.
4. Writes one JSON per system per query to `<out_dir>/<system>/<query_id>.json`, with the top-K, the score, the latency, the `verifiable` flag, the `extras`, and a SHA-256 of the JSON.
5. Computes a SHA-256 over the union of the per-query JSONs and returns it as the `RunResult.bind_hash`. The h2h report cites this hash as the report-binding.

The runner is the only place that calls `System::build` and `System::query`. The metrics live in `metrics.rs`; the JSON writer lives in `json_out.rs`; the report template lives in `report.rs`. The runner is a glue function, not a place for new logic.

## 5. The per-task system implementations

For the AU metadata task, the three systems are:

- `WebfoldAu` — reads the freeze from the iotaDB substrate via the `Corpus` trait, runs the `retrieve_sparse` + `retrieve_dense` + `fuse_rrf` face calls (per the table-schema memo §5, rewritten for the AU metadata's `ot:ckan_dataset` / `ot:ckan_resource` rows). The answer is `verifiable: true` because every record is in the freeze.
- `FirecrawlAu` — calls `firecrawl.dev`'s metadata-extraction endpoint on the same queries. The answer is `verifiable: false` because the answer is computed on demand, not from the freeze.
- `ExaAu` — calls `exa.ai`'s search endpoint on the same queries. The answer is `verifiable: false`.

For the code-search task, the three systems are:

- `WebfoldCode` — reads the freeze from the swh-shape substrate via the `Corpus` trait, runs the `row::scan` + `column::fold` + `posting::inter` + `edge::reach` face calls (per the table-schema memo §5). The answer is `verifiable: true`.
- `FirecrawlCode` — calls `firecrawl.dev`'s code-targeted endpoint. `verifiable: false`.
- `ExaCode` — calls `exa.ai`'s code-search endpoint. `verifiable: false`.

Each system implementation is a single Rust file under `systems/`. The implementations share nothing but the `System` trait; they can be replaced without affecting the harness.

## 6. The per-task corpus loaders

For the AU metadata task, the corpus loader reads `webfold-dag/eval/iotadb-code-search-corpus/manifest.json` (per the corpus DoD memo §3) and the `~/.cache/au-open-data-search/data-sa-cc-by-50-20261010/records.jsonl` for the record contents. The `Record.extras` for the AU metadata is `{ organisation, resource_count, harvest_source_url, metadata_modified }`.

For the code-search task, the corpus loader reads the same `manifest.json` and the `webfold-dag/eval/iotadb-code-search-corpus/repos/<n>/<commit_sha>.json` per-repo metadata. The `Record.extras` for the code-search is `{ swhid, path, kind: "origin" | "snapshot" | "release" | "revision" | "directory" | "content" }`.

The two corpus loaders share the manifest reader; the per-task part is the `Record.extras` and the `record()` accessor.

## 7. The negative-control test helper (in `negative_control.rs`)

```rust
pub fn deliberately_wrong_scorer(_: &Query, _: &Record) -> f64 { 0.0 }
pub fn correct_scorer(q: &Query, r: &Record) -> f64 {
    // the per-task right scoring function
}
```

The two scorers are simple functions of the query and the record. The test asserts:

- `ndcg_at_k(rank_under_wrong_scorer, gold, partial, 10) < 0.1` for every heldout query (the wrong scorer produces a flat ranking, so nDCG is at chance).
- `ndcg_at_k(rank_under_correct_scorer, gold, partial, 10) >= 0.5` for every heldout query whose `judgment == Relevant` (the right scorer beats the wrong one by a clear margin).

The two assertions are the negative and positive controls. The test runs as `cargo test -p iotadb-h2h --test negative_control` and must pass before any h2h report is recorded. The test is the same for both task families; the per-task right scorer is in `tasks/au.rs` and `tasks/code.rs`.

## 8. The report layout (in `report.rs`)

The report template is shared, with the per-task part in the `Inputs` and `Limitations` sections. The nine sections are:

1. **TL;DR** (one paragraph).
2. **Inputs** (corpus, query set, machine, harness revision, raw output hashes).
3. **Quality columns** (nDCG@10, recall@50).
4. **Speed columns** (p50 / p95 with N=20 repeats, dropping the first 5).
5. **Verifiability** (which answers are offline-computable).
6. **Limitations** (query set size, the 5-repo sample, the rights basis, what was not run).
7. **Adversarial review** (a one-page response from a separate reviewer who runs the harness with one column changed).
8. **Negative control evidence** (the test output, with the SHA-256 of the test binary).
9. **DoD check** (the original task description's bullets, each with "pass / partial / not measured").

The report is generated by a small templater in `report.rs` that reads the `RunResult` and writes the Markdown file. The output is a single file, in the same path for both task families: `webfold-dag/reports/iotadb-{au,code}-search-h2h-report.md`. The shared template is the `report::render(run: &RunResult, kind: ReportKind) -> String` function.

## 9. The binary entry point (in `main.rs`)

```rust
fn main() {
    let args: Args = argh::from_env();
    match args.task.as_str() {
        "au"   => run_au(args),
        "code" => run_code(args),
        _ => panic!("unknown task: {}", args.task),
    }
}
```

The `run_au` and `run_code` functions are the only per-task entry points. They build the corpus, load the query set, construct the three system implementations, call `runner::run`, and render the report. The two functions are short; the per-task work is in the system implementations and the corpus loader.

## 10. The CI test (in `tests/negative_control.rs`)

The CI test is one file, with one test per task family:

```rust
#[test] fn au_negative_control() { /* ... */ }
#[test] fn code_negative_control() { /* ... */ }
```

The test runs the runner with `deliberately_wrong_scorer` and asserts that the nDCG is at chance. The test then runs the runner with `correct_scorer` and asserts that the nDCG is above the heldout median. The two assertions are the negative and positive control. The test must pass before any h2h report is recorded; a failure is a finding, not a string difference.

## 11. The order of operations

The harness skeleton is one commit. The per-task system implementations are six more commits (three per task family). The per-task corpus loaders are two more commits. The per-task reports are two more commits. The total is eleven commits; the order is the one that produces the smallest amount of parallel work.

1. The harness skeleton (this memo, one commit).
2. The AU metadata corpus loader (one commit).
3. The code-search corpus loader (one commit).
4. The AU metadata `WebfoldAu` system (one commit).
5. The AU metadata `FirecrawlAu` system (one commit).
6. The AU metadata `ExaAu` system (one commit).
7. The AU metadata report (one commit, after the freeze + queries are approved).
8. The code-search `WebfoldCode` system (one commit).
9. The code-search `FirecrawlCode` system (one commit).
10. The code-search `ExaCode` system (one commit).
11. The code-search report (one commit, after the freeze + queries are approved).

The order is the one that produces the smallest amount of parallel work; the per-system implementations are independent and can be done in any order, but the report is the last commit because it is the system-of-record for the comparison.

## 12. The DoD for the harness skeleton

- One Rust crate, `webfold-dag/eval/iotadb-h2h/`, with one binary, one library entry, the `System` and `Corpus` traits, the `QuerySet` type, the four-column metrics, the JSON writer, the runner, the report template, and the negative-control test helper.
- One shared binary that runs the AU metadata and the code-search task families.
- One shared test that runs the negative and positive control.
- One shared report template that generates the nine-section report for both task families.
- No new code, no new tree, no new claim. The memo is the design.

## 13. Evidence pointers

- Task description: Operately `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`.
- Cross-task alignment memo: `webfold-dag/reports/au-and-code-search-shared-substrate-memo.md` (commit `9724715`).
- AU metadata DoD: `webfold-dag/reports/au-comparison-readiness-blocker.md` (commit `b2db109`); `au-comparison-freeze-a-CvEFIW3H66Iaxgn6ffXCN7`; `au-comparison-create-and-DNq0JvKhGh61bbIIgIlVgL`; `au-comparison-run-lexical-DJQurpZC06c3PD0mT8TKxp`; `au-comparison-paired-and-DxWftaijhNJ9OSPoiw7xEv`.
- Code-search design memos: `webfold-dag/reports/github-scale-code-search-research-memo.md` (commit `aea9d34`), `webfold-dag/reports/iotadb-github-code-search-architecture-memo.md` (commit `7839a23`), `webfold-dag/reports/iotadb-code-search-table-schema-memo.md` (commit `9924dab`), `webfold-dag/reports/iotadb-code-search-ontology-generation-memo.md` (commit `f900298`), `webfold-dag/reports/iotadb-code-search-corpus-dod-memo.md` (commit `3a9f93d`).
- Substrate ontology store: `projects/.agent-work/factory/iotadb/src/ontology/store/mod.rs:451-720`.
- Substrate `Db` API: `projects/.agent-work/factory/iotadb/src/lib.rs:8198-8250`.
- Substrate vector face: `projects/.agent-work/factory/iotadb/src/vector.rs:1529-2161`.
- Substrate `Lorelake::merge_from`: `projects/.agent-work/factory/iotadb/src/lib.rs:3623-3690`.
- Ptyktos engine priors: `webfold-dag/docs/diagrams-engine.md:122-125` (the five face call names), `:150-160` (the trichotomy two-channel cancel), `:246-247` (the unimplemented-planner caveat).
