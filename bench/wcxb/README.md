# WCXB: webfold on the Web Content eXtraction Benchmark

[WCXB](https://github.com/Murrough-Foley/web-content-extraction-benchmark) (Foley, 2026,
[arXiv 2605.21097](https://arxiv.org/abs/2605.21097), CC-BY-4.0) has 2,008 human-reviewed pages from
1,613 domains in seven page types: 1,497 development pages and 511 held-out test pages. The metric is
word-level F1 (bag of lowercase `\w+` tokens) against each page's plain-text `main_content`, plus
`with` and `without` snippet checks, computed by the benchmark's own `evaluate.py`.

## Result, 2026-10-14

webfold `md` as shipped, one page at a time, scored with the unmodified `evaluate.py`.
Markdown is projected to plain text first (links keep their label, images and markup are dropped).

| Split | F1 | Precision | Recall | `with` present | `without` leaked (lower is better) |
|---|---:|---:|---:|---:|---:|
| dev (1,497) | **0.779** | 0.721 | 0.927 | 79.2% | 34.7% |
| test (511) | **0.815** | 0.743 | 0.968 | 87.5% | 32.9% |

Scored on the raw Markdown with no projection, F1 is 0.633 (dev) and 0.663 (test), because link URLs
and markup count as extra words. The projection is our assumption: the benchmark does not say how
Markdown outputs are converted before scoring.

### F1 by page type, development set

Other systems' columns are the published baselines from the WCXB README, not re-run here.

| Page type | webfold | rs-trafilatura | MinerU-HTML | Trafilatura | dom-smoothie | Readability |
|---|---:|---:|---:|---:|---:|---:|
| article (793) | 0.876 | 0.932 | 0.928 | 0.926 | 0.908 | 0.825 |
| documentation (91) | **0.896** | 0.932 | 0.838 | 0.888 | 0.868 | 0.736 |
| service (165) | **0.802** | 0.844 | 0.824 | 0.763 | 0.714 | 0.604 |
| listing (99) | 0.678 | 0.707 | 0.710 | 0.589 | 0.596 | 0.496 |
| collection (117) | **0.617** | 0.716 | 0.506 | 0.553 | 0.504 | 0.445 |
| product (119) | 0.548 | 0.641 | 0.619 | 0.567 | 0.502 | 0.407 |
| forum (113) | 0.473 | 0.808 | 0.794 | 0.585 | 0.530 | 0.466 |
| **overall** | **0.779** | 0.859 | 0.827 | 0.791 | 0.762 | 0.675 |

Held-out test set, overall F1: rs-trafilatura 0.893, Trafilatura 0.833, **webfold 0.815**,
dom-smoothie 0.808, Readability 0.726.

Webfold's per-type F1 on the test set: article 0.872, documentation 0.919, service 0.808,
listing 0.757, collection 0.693, forum 0.661, product 0.653.

## Update, 2026-10-15: trained single-page block selection

`webfold md` now keeps only blocks a small two-stage tree model scores as main content
(webfold `bench/docs/WCXB-MAIN-SELECT.md`). The model was trained on the development split only; the test
split was scored once, after it was frozen. Same runner, same unmodified `evaluate.py`, same
plain-text projection.

| Split | F1 | Precision | Recall | `without` leaked |
|---|---:|---:|---:|---:|
| test (held-out, 511) | **0.861** | 0.834 | 0.931 | 16.0% |
| dev, in-sample (1,497) | 0.835 | 0.816 | 0.903 | 16.0% |
| dev, 5-fold cross-validated | 0.812 | 0.801 | 0.883 | n/a |

Held-out test F1 by type: article 0.920, documentation 0.927, service 0.830, listing 0.765,
forum 0.764, product 0.750, collection 0.734. Before the change the held-out test F1 was 0.815.
Published test F1: rs-trafilatura 0.893, Trafilatura 0.833. The dev in-sample row is not evidence,
because the model trained on those pages. Median `md` process time stayed at 6.1 ms (test).

## superdocuments' HTML path, 2026-10-23

`superdocuments::document::convert_bytes("html", ..)` at revision `786e8bd` (identical on main
`c1cac3f`), same pages, same unmodified `evaluate.py`, same plain-text projection:

| Split | F1 | Precision | Recall | `without` leaked | median per page |
|---|---:|---:|---:|---:|---:|
| dev (1,497) | 0.7625 | 0.7085 | 0.9085 | 33.8% | 0.9 ms |
| test (511) | 0.797 | 0.734 | 0.943 | 32.7% | 0.5 ms |

That is below webfold `md` before selection (test 0.815), webfold `md` with selection (test 0.861)
and the published Trafilatura figure (test 0.833). Its `html` module is a diverged fork of webfold's
extractor with no main-content selection. Runner: a 15-line program calling `convert_bytes` per
page; scoring: the same projection and `evaluate.py` as above.

## What this says

- Overall, webfold sits between dom-smoothie and Trafilatura on dev (0.779 against 0.762 and 0.791)
  and between them on test (0.815 against 0.808 and 0.833).
- Recall is the highest of any published dev baseline (0.927, against 0.890 for rs-trafilatura; the
  baselines publish no test recall). Precision is the weak side (0.721 dev, 0.743 test).
  The output keeps navigation and header chrome: on a sampled page `md` kept the skip link, author
  avatar and date and time stamps. Roughly a third of `without` snippets leak through.
- It beats Trafilatura on documentation, service, collection and listing. It trails on article,
  forum and product, and forum (0.473) is the largest gap by far.

## Why this is not webfold's best case

webfold removes page chrome by recurrence across pages of the same site (a template fold). WCXB has
about one page per domain, so that signal is absent and `md` works on one page alone. This run
measures the single-page configuration only. It says nothing about multi-page crawl quality.

## Conditions and limits

- webfold `main` at `1e5884e`, release build, `webfold md <file>`, one process per page, 4 workers.
  An earlier build (from `f5e3226`) gave identical scores, so the intervening extraction changes
  do not alter `md` output on this corpus.
- Dataset commit `c039d5ee9f5a3a984a0e167e63aacd04e76e78a9`. `evaluate.py` sha256 prefix `ae4ad6299e190177`.
- Median 5.9 ms per page including process start (dev), p99 18 ms. Single run, no repetitions, so
  the timings are indicative only.
- Page-type labels and ground truth are the benchmark's. No tuning was done against either split.
- Third-party baselines are as published by the benchmark author, who also wrote rs-trafilatura.

## Reproduce

Rust, in `bench/tests/harness/wcxb` (the Python scripts are gone; see its README for what was and was not compared):

```bash
git clone https://github.com/Murrough-Foley/web-content-extraction-benchmark /path/to/wcxb
for s in dev test; do
  cargo run --release -p webfold-wcxb -- run /path/to/wcxb $s /path/to/webfold out/
  cargo run --release -p webfold-wcxb -- score /path/to/wcxb $s out/$s.text.json
done
cargo run --release -p webfold-wcxb -- verify /path/to/wcxb   # the committed predictions against expected.json
```

Re-run on 2026-11-04 with the Rust harness: dev F1 0.8351, test F1 0.8608 (the figures above).
