# NEEDLE × Webfold — REPORT.md

Placeholder. Populate after running:

```bash
# 1. Run NEEDLE against one or more upstream engines.
needle generate
needle run --engines=keenable,exa,perplexity --out=raw/needle_<engine>.jsonl

# 2. Pipe each engine's top-5 URLs through Webfold.
for engine in keenable exa perplexity; do
    python3 bench/scripts/pipeline_webfold.py --in raw/needle_${engine}.jsonl \
        --out raw/needle_${engine}.webfold.jsonl
done

# 3. Compare engine-snippet nDCG@5 vs Webfold-extracted nDCG@5.
python3 bench/scripts/compare.py --engines=keenable,exa,perplexity \
    --judge=openrouter/anthropic/claude-sonnet-4.5 \
    --out RESULTS.json
```

## Headline table (5 vertical × 3 engines)

(All numbers closed-form per the NEEDLE protocol — `nDCG@5` with
duplicate-URL penalty for News + Deep-tail, answer-recall@5 for
Finance, identifier-match for Scholar + Legal. Ultimate ceiling
shown in the rightmost column.)

| vertical | engine | engine-only nDCG | webfold-piped nDCG | delta | ultimate ceiling |
|---|---|---:|---:|---:|---:|
| News | Keenable | tbd | tbd | tbd | tbd |
| News | Exa | tbd | tbd | tbd | tbd |
| News | Perplexity | tbd | tbd | tbd | tbd |
| Finance | Keenable | tbd | tbd | tbd | tbd |
| Finance | Exa | tbd | tbd | tbd | tbd |
| Finance | Perplexity | tbd | tbd | tbd | tbd |
| Scholar | Keenable | tbd | tbd | tbd | tbd |
| Scholar | Exa | tbd | tbd | tbd | tbd |
| Scholar | Perplexity | tbd | tbd | tbd | tbd |
| Deep-tail | Keenable | tbd | tbd | tbd | tbd |
| Deep-tail | Exa | tbd | tbd | tbd | tbd |
| Deep-tail | Perplexity | tbd | tbd | tbd | tbd |
| Legal | Keenable | tbd | tbd | tbd | tbd |
| Legal | Exa | tbd | tbd | tbd | tbd |
| Legal | Perplexity | tbd | tbd | tbd | tbd |

(Three columns per `fold/AGENTS.md` `REG-1`: quality = `nDCG@5`,
speed = NEEDLE's published latency percentiles per engine, baseline
= NEEDLE's own `ultimate` oracle ceiling.)
