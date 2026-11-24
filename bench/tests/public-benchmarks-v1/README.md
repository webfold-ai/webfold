# public-benchmarks-v1: public benchmarks registered for the evaluation corpus (Firecrawl benchmarks page, Openbenchmarks, third-party studies)

Start at `REGISTRY.md` (13 entries; generated from `registry/registry_data.py`). Each entry has: who ran it, licence, exactly what is public, task and scoring, status
(`not run: needs <what>`, `registered only`, or a clearly labelled proxy), figures **quoted, not re-run by us** with URL and read date, caveats from the source, and
**what it does not show**. Quoted figures are checked against the live page text by `registry/verify_quotes.py` (page sha256 retained).

| benchmark | one command | protocol | what exists |
|---|---|---|---|
| Registry of all of the above | `python -I registry/verify_quotes.py registry/results/<date> && python -I registry/dataset_facts.py registry/results/<date> && python -I registry/make_registry.py registry/results/<date>` | `REGISTRY.md` | 13 entries, 45 quoted figures |
| OB-Code page-reading proxy (public 30 tickets) | `sh obcode/run.sh` | `obcode/PROTOCOL.md` | run 2026-11-12: 0 scorable pages (robots.txt, 404, JS shells); adapter for the public runner, contract-tested, not run end to end |
| DevDex docs-survival (OUR derived metric) | `sh devdex-docs/run.sh` | `devdex-docs/PROTOCOL.md` | see `devdex-docs/results/<date>/report.md` |
| Firecrawl 1,000-URL scrape benchmark | (owned elsewhere) | `bench/tests/firecrawl-scrape-v1/METHOD.md` | registered only; link in the registry |

Rules followed: identical bytes to every extractor; official code imported not re-implemented where it exists (OB judge); every figure from a retained run artifact; proxies are
labelled and never ranked against a vendor board; third-party datasets and page text are not committed (`data/` is gitignored); polite fetching (UA, robots.txt, 1 request per 2 s
per host, concurrency 2). Requires a venv with the packages in `SOURCES.md` and `WEBFOLD_BIN` pointing to a prebuilt `webfold`.
