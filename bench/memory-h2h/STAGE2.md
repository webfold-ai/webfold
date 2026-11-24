# Stage 2 plan

Source of the design: Operately research docs E9mKOPoUPZh0O8flaGuOKw (part 1) and FhBZS5ycEZruTc1jrPbbhb (part 2, section 8).
Stage 1 (this branch) is the baseline on memvid-core / maw / screenshot-memory; stage 2 plugs the systems below into the SAME
`Backend` trait, corpus and metrics.

## Systems (same machine, same held-out data)
iotaDB posting BM25; iotaDB/memoryfold hybrid; the `.seed` mmap boot image; a PageIndex-style tree (hierarchical `Hit.path`);
and, for screenshots: pHash-skip + RRF fusion in Rust, OCR engines (ocrs / Tesseract / RapidOCR-via-ort),
ColSmol-256M + MUVERA prefilter + exact MaxSim, an accessibility/DOM text lane, optional OmniParser element index.

## Held-out sets (split by site/session, never by image)
A public web (Multimodal-Mind2Web test_website / test_domain), B public UI (VisualWebBench, ScreenSpot-Pro/v2; generated queries
labelled SYNTHETIC), C documents (ViDoRe v3 HR, to validate MaxSim against published numbers), D private realistic stream through
the ScreenLeak/pii-svc redaction boundary (never published), E negative controls (shuffled-character OCR, random ranker,
redacted vs non-redacted leak probe).

## Screenpipe replacements (owner pointer, 2026-11-15): Pensieve and Dayflow; ScreenLeak benchmark kept
Licences read from the repos (GitHub API, 2026-11-15), not from a summary:
- **Pensieve** (github.com/arkohut/pensieve, formerly Memos): Apache-2.0 (`LICENSE`), Python, 1,403 stars, last push 2026-07-19,
  not archived. README: screenshots + OCR, full-text and vector search (SQLite or PostgreSQL+pgvector), Ollama / OpenAI-compatible
  models, plugins, HTTP API; "Mac and Windows (Linux support is in development)". PLAN: run it as a BLACK-BOX baseline for the
  ingest/OCR/index/search SERVICE on Linux by feeding the frozen encoded-frame corpus through its HTTP API (we are not testing its
  Linux screen capture, which is unsupported). Python is acceptable for an external baseline only; no Pensieve code is copied
  into product repos (Apache-2.0 would permit lifting with attribution, but that is a separate owner decision).
- **Dayflow** (github.com/JerryZLiu/Dayflow): MIT (`LICENSE`), Swift, 7,446 stars, last push 2026-11-13. macOS 14+ only, so it
  is NOT runnable on this Linux box: treat it as a design reference (screen activity -> timeline/journal summaries), not a
  benchmark system, unless a macOS host is provided. Beware the name collision with 0xblewalker/dayflow (different project).
- **ScreenLeak/`pii-svc` benchmark** stays: the retracted 2026-09-12 text-only Screenpipe comparison is replaced by a valid
  service-level head-to-head: Pensieve (and our own pHash+RRF+OCR pipeline) consume the SAME encoded-frame corpus through their
  real process boundaries, with `pii-svc` redaction measured on the same frames (leak probe: planted PII must not appear in
  any index or search result). Locate the ScreenLeak harness first (it is referenced from webfold-devex `screenpipe-bench-doc.md`).

## Screenpipe: DROPPED (owner decision, 2026-11-15)
Screenpipe is not a benchmark system and no Screenpipe binary is run for this benchmark. Reason on record: its repository's only
`LICENSE.md` (mediar-ai/screenpipe at commit `a9742080bdd2970b73c7e2728e1901b8d0d6584f`, file sha256
`17e39cd5eb995ea4b41afc66d1e8b5ee7f4c7a67383dc24b2ddecca33230d5c7`) is the "Screenpipe Commercial License". The retracted
2026-09-12 Screenpipe-vs-pii-svc text-only comparison must not be cited either.
