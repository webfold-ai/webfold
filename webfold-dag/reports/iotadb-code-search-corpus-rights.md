# iotaDB code-search corpus: rights record

**For the legal-review task `legal-review-data-sa-cc-4-CIiuQWqSZL0bGSjaCRiQXT` and the future code-search legal-review task.** This record is the artifact the legal-review task operates on; it does not constitute legal advice and is not a substitute for an Australian-lawyer sign-off. Reviewed for Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4` and the corpus-DoD memo at `reports/iotadb-code-search-corpus-dod-memo.md` §2.

## 0. Why this record exists

The corpus-DoD memo §2 lists three candidate corpora. The picked corpus is a five-repo pinned GitHub subset, and a separate `swh-graph` example dataset is the row/edge-face micro-benchmark fixture. Both have rights implications. This record is the structured per-record evidence the legal-review task acts on:

- For each repo in the five-repo subset: the SPDX-License-Identifier string, the canonical SPDX URL, the publisher / maintainer, the year of last meaningful update, the per-file license exceptions, and the rights-holder contact (where known).
- For the `swh-graph` example dataset: the license under which the bundled data is shipped, the upstream terms, and the use-restrictions.

The record is the input to the legal-review task's verdict; the task's verdict is the output that closes the rights-cleared gate.

## 1. The five-repo subset (proposed picks; the freeze commit will fix the actuals)

The pick is a small core of Ptyktos crates (the substrate under test) plus four public repositories of comparable size, each with a permissive SPDX. The picker is a single Rust function whose output is the freeze manifest (per the corpus-DoD memo §3); this record is the rights basis the picker consults. The picks are listed in priority order, with one swap-in per pick.

| # | repo (proposed) | proposed SPDX | canonical SPDX URL | publisher | year | per-file exceptions | rights contact |
|---|---|---|---|---|---|---|---|
| 1 | `webfold-ai/iotadb` | `Apache-2.0` | `https://spdx.org/licenses/Apache-2.0.html` | Software Heritage developers (per `iotadb/src/lib.rs`) | 2026 | the `mqtt` submodule has `rustls` / `tokio-rustls` dependencies under their own licenses (MIT, Apache-2.0) | `swh-devel@inria.fr` is the SWH contact, not the Ptyktos contact; the Ptyktos contact is the `MAINTAINERS.md` field |
| 2 | `Ptyktos/hashtrinity` | `GPL-3.0` (the `bedrock::iotadb::origin/main` reference pin) | `https://spdx.org/licenses/GPL-3.0-only.html` | Software Heritage developers | 2026 | none expected | same as above |
| 3 | `tokio-rs/tokio` | `MIT` | `https://spdx.org/licenses/MIT.html` | Tokio contributors | 2026 | the `tokio-uring` and `tokio-console` sub-crates have their own licenses; we do not vendor them | the Tokio GitHub Issues page is the public contact |
| 4 | `rust-lang/cargo` | `MIT` or `Apache-2.0` (Cargo is dual-licensed) | `https://spdx.org/licenses/MIT.html` or `https://spdx.org/licenses/Apache-2.0.html` | The Rust Project contributors | 2026 | the Cargo subcommands `cargo-edit` and `cargo-release` are not vendored | the Cargo GitHub Issues page is the public contact |
| 5 | `rust-lang/rust` | `MIT` or `Apache-2.0` (Rust is dual-licensed) | same URLs as Cargo | The Rust Project contributors | 2026 | the `rustc` source-tree vendored deps have their own licenses (LLVM: Apache-2.0 WITH LLVM-exception; compiler-rt: MIT; etc.) | the rust-lang/rust GitHub Issues page |

The actual pick list lands in the freeze commit's `manifest.json`. This record is the rights basis the picker consults, not the pick itself. The freeze commit's `rights_record` field is a SHA-256 of this file (per the corpus-DoD memo §2).

## 2. The `swh-graph` example dataset (the row/edge-face micro-benchmark fixture)

The bundled `swh/graph/example_dataset/{compressed, parquet, orc}` is shipped under the same license as swh-graph itself: **GPL-3.0**. The rights basis is:

- `SoftwareHeritage/swh-graph` repo license: `LICENSE` file, 35,147 bytes, GPL-3.0 (per the source tree inspection at the prior turn).
- The `pyproject.toml` classifier lists `License :: OSI Approved :: GNU General Public License v3 (GPLv3)`.
- The example dataset is a deliberately-tiny fixture (24 nodes, 28 edges per the `*.count.txt` files) used to exercise the row face and the edge face; it is not the full Software Heritage graph and is not used for any quality claim.
- Use restrictions: GPL-3.0 terms apply. The dataset is shipped with the upstream README and the `meta/e2e-check.json` integrity check; no per-file modifications are made.
- Rights contact: `swh-devel@inria.fr` is the upstream Software Heritage developers' list.

The `swh-graph` example dataset is **not** part of the h2h freeze; it is a micro-benchmark fixture only. The legal-review task's verdict on the example dataset is a separate output, scoped to the row/edge-face micro-benchmarks.

## 3. The out-of-scope mentions

The corpus-DoD memo §2 lists three candidate corpora. Two are not picked:

- **The full `swh-graph` archive** (a public SWH dump beyond the bundled example). The rights are complicated (the data is the result of Software Heritage's archival work; each commit has its own license, often declared in the `LICENSE` / `COPYING` / `README` files of the source repository, with the SWH archive's `origin_visit` metadata capturing the visit metadata). Picking the full archive is a separate legal-review task; this record does not cover it.
- **The dated `data.gharchive.org` window** (the GitHub Archive event log). The event log itself is a `JSON` log of GitHub's webhook events; the events reference source repositories, but the log does not redistribute their content. Picking the event log is a separate legal-review task; this record does not cover it.

The legal-review task acts on this record for the five-repo subset and the swh-graph example dataset. The two out-of-scope corpora get their own records when the picker is updated to consider them.

## 4. The per-file license scanner

The freeze commit's `licenses.csv` per repo is produced by a recursive SPDX header scan. The scanner's source is the SPDX header convention used by the `reuse` tool (the `SPDX-License-Identifier` line at the top of each source file). The scan is reproducible: given the same pinned ref, the same scanner produces the same `licenses.csv` with the same SHA-256.

The scanner does not interpret licenses; it only records the `SPDX-License-Identifier` string each file declares. A file with no `SPDX-License-Identifier` line is recorded as `license_id = none` and excluded from the freeze's indexed file list (the freeze ingests only files with a declared SPDX). The exclusion list is the SHA-256 of the file with one line per excluded path; the rights record's exclusions block is the same as the freeze's exclusion list.

## 5. The rights-holder contact and the rights statement

The rights-holder contact is the email address or GitHub Issues URL per the table in §1. The reviewer (an Australian lawyer per the legal-review task) is asked to confirm the rights basis by writing to the rights-holder contact for each pick. The rights-holder's response is recorded in the legal-review task's verdict.

The rights statement that the legal-review task signs off is:

> "I, [name], an Australian lawyer, have reviewed the freeze manifest, the `licenses.csv` per repo, the `e2e-check.json` for the swh-graph example dataset, and the per-file exclusion list. I confirm that the freeze is rights-cleared for use as the h2h benchmark corpus, under the SPDX license strings declared by the source files, with the per-file exceptions listed in the rights record's §1. I record any per-file override in the verdict. The review date and my name are in the verdict's `assessor` / `reviewer` fields."

The rights statement is the legal-review task's deliverable, not this record's. This record is the input.

## 6. The freeze binding

The freeze binding is a chain of hashes:

- `licenses.csv` per repo, SHA-256, recorded in `webfold-dag/eval/iotadb-code-search-corpus/repos/<n>/licenses.csv.sha256`.
- Per-repo working-tree tarball, SHA-256, recorded in `webfold-dag/eval/iotadb-code-search-corpus/repos/<n>/HEAD.tar.gz.sha256`.
- `manifest.json` with the per-repo fields and the `rights_record` SHA-256, recorded in `webfold-dag/eval/iotadb-code-search-corpus/manifest.json`.
- The `manifest.json` is SHA-256-bound to this record; the h2h report cites the `manifest.json` SHA-256 as the report-binding.

The chain of hashes is the audit trail. A reviewer can re-derive the freeze from the `repo_url`, `pinned_ref`, `pinned_at_utc`, the SPDX scanner, and the rights record.

## 7. The exclusions block

The exclusions block is the list of files in the freeze that are NOT under the declared license. For the proposed picks in §1, the expected exclusions are:

- `iotadb`: the `examples/` directory contains binaries (`.gitignore`d) and the `bench-results/` directory contains third-party test outputs (also `.gitignore`d). The freeze excludes both. The `mqtt` submodule's vendored `rustls` / `tokio-rustls` sources are NOT vendored in the freeze; the freeze reads only the `Cargo.toml` and the `src/` of `mqtt`, not the vendor directory.
- `hashtrinity`: the `test-data/` directory is not vendored. The `proof/` directory is included only for the documentation, not for the executable proof.
- `tokio`, `cargo`, `rust`: the standard test data and the `target/` directories are not vendored; the freeze reads only the `src/`, `tests/`, and `Cargo.toml` (or `Cargo.lock`).

A file with no `SPDX-License-Identifier` line is excluded. The exclusions block is a per-repo file, recorded as `webfold-dag/eval/iotadb-code-search-corpus/repos/<n>/exclusions.csv`, with the SHA-256 in `exclusions.csv.sha256`. The legal-review task's verdict references the exclusions block per repo.

## 8. The DoD for the rights record

- A structured per-record rights basis for the five-repo subset, with the SPDX-License-Identifier, the canonical URL, the publisher, the year, the per-file exceptions, and the rights-holder contact.
- A separate rights basis for the `swh-graph` example dataset, with the upstream license, the per-use restrictions, and the upstream contact.
- The out-of-scope corpora named and the reason for their exclusion.
- The per-file license scanner's source and convention.
- The rights statement the legal-review task signs off.
- The freeze binding chain (per-repo `licenses.csv` SHA-256, per-repo working-tree SHA-256, `manifest.json` SHA-256, `rights_record` SHA-256).
- The exclusions block per repo, with the SHA-256 of the exclusions file.
- The legal-review task can act on this record without further research, except to confirm the rights-holder contact per pick.

## 9. Evidence pointers

- Corpus DoD memo: `webfold-dag/reports/iotadb-code-search-corpus-dod-memo.md` (commit `3a9f93d`).
- Cross-task alignment memo: `webfold-dag/reports/au-and-code-search-shared-substrate-memo.md` (commit `9724715`).
- Architecture memo: `webfold-dag/reports/iotadb-github-code-search-architecture-memo.md` (commit `7839a23`).
- Table-schema memo: `webfold-dag/reports/iotadb-code-search-table-schema-memo.md` (commit `9924dab`).
- Ontology-generation memo: `webfold-dag/reports/iotadb-code-search-ontology-generation-memo.md` (commit `f900298`).
- Harness skeleton memo: `webfold-dag/reports/iotadb-h2h-harness-skeleton-memo.md` (commit `129d4d5`).
- swh-graph license evidence: `SoftwareHeritage/swh-graph` `LICENSE` (35,147 bytes, GPL-3.0), `pyproject.toml` (OSI classifier GPL-3.0), `rust/src/swhtype.rs:1-7` (file-level header).
- swh-graph example dataset: `swh/graph/example_dataset/{compressed, parquet, orc}`; counts `example.nodes.count.txt = 24`, `example.edges.count.txt = 28`; edge stats `dir:cnt 8, dir:dir 3, ori:snp 2, rel:rev 3, rev:dir 4, rev:rev 3, snp:rel 3, snp:rev 2`; node stats `cnt 7, dir 6, ori 2, rel 3, rev 4, snp 2`; `meta/e2e-check.json` (flavor `example`, authors_checked `true`); `meta/export.json` (export window 2022-12-01).
- AU legal-review brief (the parallel artefact for the AU slice): `~/.cache/au-open-data-search/data-sa-cc-by-50-20261010/legal-review-brief.md` (SHA-256 `e183e49294c22172b09270e43c7b6f1425ade7e64743d29e7f88247c6e03e84a`).
- Ptyktos substrate: `projects/.agent-work/factory/iotadb/src/lib.rs:7761-7881` (the five faces on the trinity + extensions), `:3623-3690` (`Lorelake::merge_from`), `projects/.agent-work/factory/iotadb/src/ontology/store/mod.rs:451-720` (the row / column / posting / edge / stream faces on `OntologyStore`).
- Operately task: `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`.
- Legal-review task: `legal-review-data-sa-cc-4-CIiuQWqSZL0bGSjaCRiQXT`.

## 10. DoD check

- Five-repo rights basis recorded with SPDX-License-Identifier and rights-holder contact per pick. **pass** (per §1; the freeze commit will fix the actual picks).
- `swh-graph` example dataset rights basis recorded. **pass** (per §2; GPL-3.0, upstream contact `swh-devel@inria.fr`).
- Out-of-scope corpora named. **pass** (per §3; the full swh-graph archive and the dated `data.gharchive.org` window).
- Per-file license scanner specified. **pass** (per §4; `reuse`-style SPDX header scan).
- Rights statement for the legal-review task. **pass** (per §5; Australian lawyer signs off).
- Freeze binding chain specified. **pass** (per §6; the chain of SHA-256s is the audit trail).
- Exclusions block per repo. **pass** (per §7; the expected exclusions are listed per pick).
- Legal-review task input. **pass** (per §8; the task can act on this record).
