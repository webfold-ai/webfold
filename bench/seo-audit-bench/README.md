# SEO audit benchmark

Compares four SEO site-audit tools on the same local fixture sites:

- webfold (this repository's Rust binary, `webfold-seo-bench` dev binary)
- SEOmator (`@seomator/seo-audit` 8.0.1, bin `seomator`)
- squirrelscan (`squirrelscan` 0.0.190, bin `squirrel`)
- is-agent-ready (erkamyaman/is-agent-ready 1.0.0, MIT; bin `is-agent-ready`, driven by `tools/isagentready.py`)

It measures accuracy (planted defects found, clean pages left alone), speed, peak memory, CPU time and
success rate. Python 3 standard library only. The Node tools are installed under `.tools/`.

## Files

| File | Purpose |
|---|---|
| `defects.json` | The defect catalogue: id, family, scope, description, incumbent ids, and the `html` ops that plant it. |
| `gen_fixtures.py` | Generates `fixtures/` from the catalogue, including `fixtures/ground_truth.json`. |
| `serve.py` | HTTPS static server for one fixture directory. Per-site routes (`_routes.json`), headers (`_headers.json`), request counting. |
| `tools/webfold.py`, `tools/seomator.py`, `tools/squirrel.py`, `tools/isagentready.py` | One adapter per tool, each with `run(url, max_pages, out_dir) -> dict`. webfold runs `$WEBFOLD_BIN <url> --json --max-pages N` (the `webfold-seo-bench` dev binary). is-agent-ready never crawls, so `max_pages` is recorded but unused; one adapter run makes two measured invocations (the default audit, then `--seo --aeo --geo`). |
| `tools/common.py` | Measured subprocess runs (wall time, CPU, peak RSS of the largest process via `wait4`, peak resident memory summed over the tool's process tree sampled from `/proc` every 100 ms, 600 s timeout, process-group kill). |
| `mapping.py` | Rule-id normalisation, COVERAGE table parsing for webfold, defect to rule mapping. |
| `scoring.py` | Per-run scoring and per-tool aggregation. |
| `run_bench.py` | Runs everything, writes `results/<UTC date>/results.json` and `report.md`. |
| `test_bench.py` | Unit tests (`python3 -m unittest -v`). |
| `webfold_extra_map.json` | Hand-written defect to webfold code map for codes outside the COVERAGE tables. |
| `clean_baseline.json` | The clean-page baseline: per tool, the rules a judgment has classed as `judgment`, `fixture-limit`, `home-page` or `model`, each with a reason. Defect-driven rules are never listed. The report prints the baseline with counts. |
| `.tools/` | npm installs of SEOmator and squirrelscan, plus webfold build logs. |

## Running

```sh
# one-time: the Node tools (already installed under .tools/)
npm install --prefix .tools @seomator/seo-audit@8.0.1
npm install --prefix .tools squirrelscan@0.0.190

# webfold: the dev binary webfold-seo-bench (always permits loopback; no seo-audit subcommand)
cargo build --release --locked --bin webfold-seo-bench -p webfold-seo
export WEBFOLD_BIN="$PWD/target/release/webfold-seo-bench"

# is-agent-ready: the upstream binary, built from its own checkout at the pinned commit
cargo build --release --locked
export ISAGENTREADY_BIN=/path/to/is-agent-ready/target/release/is-agent-ready

python3 gen_fixtures.py          # writes fixtures/ (deterministic)
python3 -m unittest -v           # unit tests
python3 run_bench.py --runs 3    # all tools, all sites, 3 runs each
python3 run_bench.py --tools webfold,squirrel --sites 'site-*' --runs 1 --out /tmp/x
```

Options for `run_bench.py`: `--tools webfold,seomator,squirrel,isagentready`, `--sites <glob>` (for example
`site-*` or `clean-site`), `--runs N` (default 3), `--max-pages N` (default 200; the largest fixture has
about 115 pages), `--out DIR` (default `results/<UTC date>`).

Each (tool, site) pair gets its own fixture server on a free port. The tool crawls from the index URL.
A run that fails (non-zero exit, timeout, unparseable output, missing binary) is recorded with its exact
error and counted against the success rate. Accuracy is pooled over the successful runs only.

## Fixtures

- `pages-site/`: a control page (`/control.html`), one page per page-scope defect (`/d/<defect-id>.html`),
  five clean pages (`/clean/1-5.html`), six static pages (about, contact, privacy, terms,
  `/authors/ana-reyes.html`, `/editorial-policy.html`) and a home page that links every page. Its robots.txt,
  sitemap.xml and llms.txt are correct.
- `site-<defect-id>/`: one site-scope defect on a small site (home, about, contact, privacy, terms, author and
  editorial pages, plus one or two pages the defect needs). Everything else is clean.
- `clean-site/`: five articles (`/articles/1-5.html`) and the six static pages, plus the home page.
- `reference-library/`: the second origin. Two plain reference pages served on 127.0.0.2 by a second
  `FixtureServer` that `run_bench.py` starts for the whole run. Clean pages link to it through
  `__ORIGIN2__`, which `serve.py` replaces with that server's base URL. It is not a scored site and is never
  crawled.
- `ground_truth.json`: for every site, `planted` (pairs of page path and defect id; `(site)` for
  site-scope) and `clean_pages`.

### Clean pages

A clean page is any entry of `clean_pages` in `ground_truth.json`. That list is the home page (`/`), the
control page, the pages-site clean and static pages, the clean-site pages, and the home, static and article
pages of each `site-*` fixture, except the pages a site-scope defect edits (those carry the defect, so they
are not clean). The scorer counts an error or warning on any of them as a false positive; info findings
are counted separately.

Clean pages are written to pass every rule that a well-built page of this kind can pass. The template
does this with real structure: subheadings, a seasonal table with a source line, two external links to
the second loopback origin (the reference library, see Limits), related guide links, a JSON-LD `@graph` whose entities have `@id`s, a WebP hero with a
`srcset`, a custom 404 page, security headers, `security.txt`, gzip, and 800 to 1000 words of plain
prose at a Flesch reading ease of 60 to 70 with no content word repeated more than 8 times on a page.
Rules a good page can reasonably fail, or that a static loopback fixture cannot satisfy, are not
engineered away. They are listed per tool in `clean_baseline.json`, and the report prints each entry with its
reason and count (see "Clean-page baseline" below).

Defects must not mark clean pages. Two were retargeted: `nofollow-internal` now links to its own defect page,
and `hreflang-invalid-code` now annotates `hreflang-no-return`, so the control page is no longer the target of
either. Two still route to clean pages by design: `redirect-chain-link` (`/old/step-two.html` redirects to
`/clean/5.html`) and `canonical-redirect-target` (redirects to `/clean/3.html`). Their duplicate and canonical
findings on those clean pages are counted, and they are outside the baseline (defect-driven).

Every page is rendered from one template. Title, description, H1, image alt and prose are generated per
page from a seed (the page key) so that titles and descriptions are unique. The prose is generated
from sentence templates that vary the topic, not hand-written copy. Defects are planted by applying the
`html` ops in `defects.json` to the rendered page; each op asserts how many times its pattern matched.

All fixtures are served over HTTPS on 127.0.0.1 with a self-signed certificate created by `serve.py`
with `openssl` (`.certs/`). The tools trust that certificate through `NODE_EXTRA_CA_CERTS`. Certificate
verification is never turned off.

### Clean-page baseline

`clean_baseline.json` lists, per tool, the error and warning rules that still fire on a clean page and that
the fixture cannot or should not satisfy. Each entry has a class and a one-line reason:

- `judgment`: a good page can reasonably fail the rule (for example, no social profiles for a fictional
  organisation, or a sameAs or postal address the fixture does not have).
- `fixture-limit`: the static loopback fixture cannot satisfy it (no Brotli, no HTTP/2, no HTTP listener,
  no real authoritative domain).
- `home-page`: the home page is a hub that lists every page, so article-length, reading-level and
  link-density rules measure its list.
- `model`: a tool's own heuristic or layout model (a filename heuristic, a desktop tap-target model, a
  fallback path).

Defect-driven rules are never baselined. A planted defect that makes a tool report something on a clean
page (for example, a site-wide missing header, or a redirect that leads to a clean page) stays counted.

**How the baseline was made.** By hand, one rule at a time, for each tool, from the clean-page findings of
the 2026-11-23 runs. For each rule the question was: could a well-built page of this kind pass it, and if
not, is the reason the page (judgment), the fixture (fixture-limit), the home page (home-page), or the tool's
model (model)? A rule was baselined only when the answer was one of the last four. Rules a template change
could satisfy were fixed in the template and are not in the file. The judgment is per tool: the same
page can be baselined for one tool and fixed for another. `scoring.load_clean_baseline` rejects an entry
without a class from the list above, or without a reason.

**What the report gives.** Each clean page is counted twice: with any error or warning (the rate that every
tool's clean-page count used before), and with an error or warning whose rule is outside the baseline.
The report prints each tool's baseline with the share of clean-page visits each rule fired on, and lists the
rules outside the baseline that fired (counted). Re-score any earlier run with the current baseline without
re-running the tools:

```sh
python3 run_bench.py --rescore results/<date>/results.json --out /tmp/rescored
```

## JavaScript-rendered defects

Four page-scope defects can only be seen after the page's script runs: an article inserted after
`DOMContentLoaded` (`js-article-content`), a title and description set by script (`js-title-description`),
a noindex tag added by script (`js-noindex-added`), and a canonical changed by script
(`js-canonical-changed`). Their scripts are external files, because the site's CSP allows only `'self'`
scripts. The article script builds its elements with DOM calls rather than HTML strings, because the page's
`require-trusted-types-for 'script'` policy blocks string HTML sinks. `clean/6.html` is the decorative
negative control: its script adds an ornament with no text and no link, and it is a clean page.

Static HTML tools see only the empty or missing parts. A tool sees the scripted state only if it renders the
page. SEOmator renders with `--render`, which is off in the benchmark configuration; squirrelscan's
rendering runs in the cloud and needs a login, so this benchmark does not use it; webfold does not run
scripts. The JS defects therefore measure each tool's configured mode, and the report says which of them
rendered.

## News-sitemap and redirect-chain classes (Orca item 782)

Six site-scope defects plant the checks the `webfold-seo` crate gained from the everyinfra/seo-skills
core-audit port (the golden unit tests of each module are in the crate; the bench measures them end to end
against the incumbent tools on the same fixtures):

| Defect | What is planted | webfold code | Incumbent ids named |
|---|---|---|---|
| `news-sitemap-stale` | a declared news sitemap whose `news:publication_date` values are months outside the 48-hour window | `NEWS_SITEMAP_STALE` | none (unclaimed by the incumbents) |
| `news-sitemap-missing-required` | entries with a `publication_date` only: no `news:publication` (name, language), no `news:title` | `NEWS_SITEMAP_MISSING_TRIO` | none (unclaimed by the incumbents) |
| `news-sitemap-redirects` | the declared `/news-sitemap.xml` answers 301 to `/news-final.xml` | `NEWS_SITEMAP_REDIRECT` | none (unclaimed by the incumbents) |
| `news-sitemap-undeclared` | `/news-sitemap.xml` is a well-formed news sitemap that robots.txt does not declare | `NEWS_SITEMAP_NOT_DECLARED` | none (unclaimed by the incumbents) |
| `redirect-drops-query` | the home page links to `/offer?utm_source=newsletter&code=7`, which 301s to `/about.html` | `REDIRECT_CHAIN_PARAM_LOST` | `seomator:links-redirect-chains` (it fired on the fixture in every run; squirrelscan's rule never did) |
| `redirect-https-to-http` | the home page links to `/insecure-hop.html`, which 301s from the https site to the http address of `/about.html` | `REDIRECT_CHAIN_DOWNGRADE` | `seomator:security-https-redirect` (it fired on the fixture in every run) |

The four news classes carry no incumbent id. Generic neighbours were named at first (the incumbents'
sitemap-valid and sitemap-in-robots.txt rules), but none fired on these fixtures in any run of the item-782
wave, so the claims were removed at review: for SEOmator and squirrelscan the news classes are unclaimed (a
miss counts in `recall_all`, not in `recall_claimed`), and `defects.json` records the reason in each class's
`mapping_notes`. The two redirect classes keep the one SEOmator rule each that fired on their fixture in
every run (`links-redirect-chains`, `security-https-redirect`); squirrelscan's redirect-chain rule never fired
on the param-dropping hop and is removed. A claimed class the claiming rule never detects distorts
`recall_claimed`, which is why the rule is evidence, not naming. The webfold codes are outside the COVERAGE tables and live in
`webfold_extra_map.json`.

Two serve-time tokens make the fixtures deterministic in shape but correct at any run date:

- `__FRESH_DATE__` is the serve time minus two hours as a W3C datetime, so a news sitemap can sit inside
  the 48-hour window (the stale fixture uses a fixed 2026 date instead).
- `__HTTP_BASE__` is the plain-http base of a companion server that `run_bench.py` starts for the same
  directory whenever a tool is served over https, so an https-to-http redirect has a target that answers.
  A tool already served over http (squirrelscan) is its own companion, and the class cannot occur in its
  run; the report scores it as not detected there.

## Rule mapping

- SEOmator: `ruleId` from `seomator audit --format json` (for example `core-title-present`) gets the
  `seomator:` prefix. These match `bench/docs/seo/incumbents` exactly.
- squirrelscan: rule ids are normalised to the incumbent spelling. The family directory is renamed
  (`a11y`→`accessibility`, `ax`→`agent-experience`, `perf`→`performance`, `schema`→`structured-data`,
  `integrity`→`site-integrity`), and `links/broken-*` maps to `reliability/broken-*`. Rules the incumbents
  do not list (`adblock/*`, `ai/site-metadata`) are kept as squirrelscan ids and are never mapped to a
  defect.
- webfold: the finding `code`. The adapter runs the `webfold-seo-bench` binary, which always permits loopback. A code detects a defect when it appears in a COVERAGE row of any of the
  defect's incumbent ids (parsed from `src/seo_rules/**/*.rs`, skipping `tests.rs`), or in
  `webfold_extra_map.json` for that defect id.

A defect is **claimed** by a tool when the tool has a rule for it: for SEOmator and squirrelscan, one of
the defect's incumbent ids appears in that tool's own rule catalogue (taken from the tool's output);
for webfold, a COVERAGE row or extra-map code exists; for is-agent-ready, one of the defect's `isagentready:`
ids is among the rules the adapter evaluated on the run (`tools/isagentready.py::evaluated_rules`, derived
field by field from the tool's two documents, since the tool lists no rule ids of its own). Is-agent-ready's
ids are the adapter's rule ids, registered per family in `docs/seo/incumbents`. It claims the five checks its
own output proved on their fixtures with a quiet clean-site control in the item-782 wave: `robots-missing`,
`sitemap-missing`, `llms-txt-missing`, `robots-disallow-all` and `answer-bots-blocked`. A class may carry no
incumbent id when its `mapping_notes` record that no incumbent rule detected it on its fixture; such a class
is webfold-only through `webfold_extra_map.json`.

## Metrics

- **Detection.** A planted (page, defect) pair is detected when the tool reports a mapped rule on that page
  (page scope), or anywhere on the site (site scope).
- **recall_all.** Detections divided by planted pairs, pooled over successful runs.
- **recall_claimed.** The same, over claimed defects only: the tool's applicable recall. The report gives the
  claimed pairs per run beside it, and a metric the tool's run cannot define reads `n/a` (is-agent-ready's
  precision on the `/d/` defect pages it never visits; a partial visit's fixture pages per second).
- **Clean-page false-positive rate.** A clean page (every `clean_pages` entry, see "Clean pages" above) is a
  false positive when it has at least one error or warning finding attributed to its URL. Info findings are
  counted separately. Findings with no URL are site-level and reported separately. The home page is scored
  as `/`, the same form the scorer uses for `/index.html`. A finding that detects the site's own planted
  site-scope defect and is attributed to the root is the detection, not a false positive: it is left out of the
  clean-page counts (an earlier version counted it twice). A run whose tool audited fewer pages than the site
  has clean pages (a non-crawling tool, or a crawl that stops at robots.txt) is scored over the clean pages the
  tool reported on only; the other clean pages are counted as not visited (`clean_pages_unvisited`) and the
  report states the count.
- **Precision on defect pages.** For each defect page: the distinct rule keys the tool reports on it (all
  severities), counted as relevant if they are the defect's mapped rules or are also reported on the
  control page. Precision is the mean of relevant/reported over defect pages where the tool reported
  something. The share of reported rules that are baseline noise is shown separately.
- **Speed.** Wall-clock seconds for each successful run. Fixture pages per second is the fixture's HTML page
  count divided by the median wall time for that site, given only when the tool audited every page of the
  fixture (a full crawl); audited pages per second is the tool's own page count over the same time and is given
  for every tool.
- **Requests.** Requests received by every server of the (tool, site) pair during the run, counted by
  `serve.py`: the fixture server and, over https, the plain-http companion an https-to-http redirect reaches.
- **Resources.** Peak RSS is `ru_maxrss` from `wait4` on the tool's child process, which is the largest
  process the child reaped. CPU is user plus system time from the same rusage. Both are per run.
  Tree peak RSS is the largest sum of resident memory over the child and its descendants at any 100 ms
  sample of `/proc`; it counts shared pages once per process (an upper bound), and a run that ends before
  the first sample has none.

## Limits

These also appear in the generated report.

- The fixtures are synthetic and local. One template generates every page. Defects are string edits to
  that template, so the pages are more uniform than real sites.
- The catalogue was written from the incumbents' rule id lists. That biases the defects toward the
  incumbents' vocabulary and can miss defects that no incumbent names.
- The origin is 127.0.0.1. Results say nothing about real networks, CDNs, WAFs, rate limits, or real
  latency. SEOmator's `links-localhost` rule fires on every page because the fixture links to 127.0.0.1.
- Clean pages are well-built articles and static pages, but they are still synthetic. The fixture cannot
  have real analytics, legal copy, sameAs profiles, a postal address, a physical author, Brotli, HTTP/2, or
  a second host, so the rules that ask for these still fire. `clean_baseline.json` lists every such rule per
  tool. Those findings count as clean-page false positives, and the baseline is what makes the count
  readable. The false-positive rate is therefore not zero for any tool; compare tools on the rules
  outside the baseline.
- The fixture server serves gzip but not Brotli (the stdlib has no Brotli) and not HTTP/2, and it has no
  HTTP listener. `perf-brotli`, `perf-http2` and `security-https-redirect` are baseline items.
- No real host is contacted. The clean pages' external links point at the reference library, a second
  loopback origin served by the benchmark on 127.0.0.2 (`__ORIGIN2__`, substituted by `serve.py`). The
  authoritative-source rules judge by real government and education hostnames, so they cannot pass on this
  origin; they are baseline items (`fixture-limit`). The remaining absolute URLs in the fixtures are the
  `.invalid` hosts that defects use on purpose, `localhost` in one defect, and XML and JSON-LD namespace
  identifiers that no tool fetches.
- The home page is a hub: it lists every page of its site so that crawlers reach each defect page. Its
  word count, reading level, link count and keyword density reflect that list, so it fails the article
  rules. Those findings are in the baseline, not engineered away.
- The image heuristics are filename heuristics. SEOmator's `images-size` treats any filename containing
  "hero" as likely large, so the hero image fires it. The hero is 800 by 450 CSS pixels in a WebP file
  that is only a solid colour.
- webfold's layout model is modelled, not rendered. Its desktop target-size check flags the nav and the
  related-guide links (48 px tall on the mobile model) because the spacing exception is not modelled. A
  few tool findings come from a fallback path (for example, a table is flagged when a page has no
  modelled layout).
- The fixture server is shared with the other benchmark runs on this machine. Time-to-first-byte of about
  one second on some pages is load on the host, not a property of the pages, so `squirrelscan:performance/ttfb`
  is a baseline item.
- squirrelscan ran with `--offline` (no cloud checks, no publishing, no telemetry). The tool refuses
  `--offline` combined with `--external-links`, so its external-link rules did not run. It ran with its
  default (quick, passive) probe level, so probe-only rules such as `crawl/custom-404` were skipped.
- squirrelscan's JSON lists at most 10 URLs for each info check (`pagesHasMore`), so its info-level findings per page are undercounted. Failing-check page lists are complete.
- SEOmator ran without `--render`, so browser-based rules did not run, and without a cloud login.
- is-agent-ready audits the page it is given plus the origin's discovery paths and never crawls, so it visits one page of
  every fixture. Its clean-page rates cover the start page only, and the report counts its other clean pages as not visited; its
  fixture pages per second is undefined; its precision on the `/d/` defect pages is not applicable; and `recall_all` is over every
  planted pair, most of which it cannot reach. The five defects it claims are the checks its own output proved on their fixtures with
  a quiet clean-site control; `recall_claimed`, its applicable recall, is over those.
- Mixed content is planted on an https origin, so it is testable. Form posting to http and password
  fields on http forms are planted with explicit http action URLs.
- Speed and memory are single-machine figures for a small number of runs. Medians are over successful
  runs only.
- A defect mapping was corrected after the first dry run: `soft-404` also lists
  `seomator:technical-404-page`, because SEOmator reports the soft-404 under that rule. The catalogue
  records this in `mapping_notes`.
