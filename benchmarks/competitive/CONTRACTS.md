# Webfold parity contracts

Historical 2026-09-15 ledger. Remote project state, external recordings and fixture conformance below have not been revalidated against the current checkout. Original scope and commands are retained; current findings are in [the adversarial review](../../docs/ADVERSARIAL-REVIEW.md).

These contracts are the comparison boundary. A peer adapter can change transport, but it cannot remove a required field or replace a browser interaction with a static page conversion.

## SERP normalization

`webfold serp <engine> <html-file> [base-url]` and MCP tool `webfold_serp_normalize` return:

```json
{
  "engine": "google",
  "classification": "results | empty | captcha | blocked",
  "error": null,
  "results": [
    {
      "rank": 1,
      "absolute_rank": 1,
      "url": "https://example.test/page",
      "title": "Example",
      "snippet": "Description",
      "ad": false
    }
  ]
}
```

The parser accepts Baidu, Bing, DuckDuckGo, Ecosia, Google and Yandex HTML. Relative search controls are excluded, canonical URLs are deduplicated, and block/no-result states stay explicit. The OpenSERP pinned fixture oracle is 19/19 exact.

## Dynamic workflow

`webfold workflow <workflow.json>` and MCP tool `webfold_workflow` accept both a compact `steps` form and Maxun's `where`/`what` form. The action surface is `goto`/`navigate`, `click`, `wait`/`wait_for_selector`, `evaluate`/`eval`, `extract`/`scrapeSchema`, plus content/markdown placeholders for callers that need a later content adapter. Extraction fields support `selector`, `attribute`, and `all`.

```json
{
  "start_url": "http://127.0.0.1:18991/t3_dynamic.html",
  "steps": [
    {"action":"click", "selector":"#next"},
    {"action":"wait_for_selector", "selector":"#status"},
    {"action":"extract", "fields": {
      "status": {"selector":"#status", "attribute":"innerText"}
    }}
  ]
}
```

The result has `url`, `captures`, `final`, and `status`. The Maxun-shaped local fixture reaches `Page 2` on 5/5 runs. Its median and p95 process timings are recorded as Webfold-only conformance observations; a whole-stack latency or cost win needs the same browser/service accounting on both products.
