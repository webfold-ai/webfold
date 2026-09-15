# OpenSERP versus Webfold: saved SERP parser report

Status: **MEASURED FIELD PARITY; PERFORMANCE UNMEASURED**.

The pinned OpenSERP parser units passed for all six listed Go packages:
baidu, bing, duckduckgo, ecosia, google and yandex. The fixture oracle replays
19 saved upstream HTML cases covering results, empty, captcha and blocked
classifications.

Webfold's `serp` entrypoint was run on every identical fixture byte. It matched
the oracle on **19/19 cases**, including normalized `rank`, `absolute_rank`,
`url`, `title`, `snippet`, `ad`, and the classification/error fields. The
adapter filters non-navigable relative controls and deduplicates canonical URLs
at the shared contract boundary. Raw JSONL output is in
`raw/webfold-serp-normalized.jsonl`; per-case stdout is under `raw/webfold/`.

This is saved-fixture conformance, not a live-engine relevance or freshness
claim. The fixtures are public upstream regression data rather than unseen
holdout pages. Parser latency and full live-query behaviour remain unmeasured
until both parsers run under the same timing harness and egress policy.
