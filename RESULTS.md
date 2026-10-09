# webfold product scanner — real-repo bench results

Date: 2026-09-19 · binary: `webfold-scanner` (release) · packs: `i18n@1` + `datainfra@1`
Method: 7 public repos fetched via codeload HEAD tarballs, scanned end-to-end
(`scripts/bench_scanner.sh`). The figures below are the historical report. This checkout does not retain
its complete raw output, immutable tarball revisions, machine identity or a
cache-reset record; the current review has not reproduced these measurements.

## Classification (quality)

| repo | expected | scanner | priority | confidence | files | verdict |
|---|---|---|---|---|---|---|
| lingodotdev/lingo.dev | LINGO_DEV | OTHER_I18N + **LINGO_DEV** | 59 | high | 892 | correct |
| tolgee/tolgee-js | TOLGEE | OTHER_I18N + **TOLGEE** | 65 | high | 900 | correct |
| opral/monorepo | INLANG | OTHER_I18N + **INLANG** | 63 | high | 1,287 | correct |
| Stirling-Tools/Stirling-PDF | (hypothesis: CROWDIN) | **OTHER_I18N** (1,138 evidence) | 36 | high | 7,992 | scanner right, hypothesis stale — verified: no `crowdin.yml` in tree |
| pocketbase/pocketbase | NO_I18N_PROBABLE | **NOT_APPLICABLE** | 30 | high | 830 | honest negative — shipped tarball has no manifest-declared UI framework (verified `ui/package.json`: vite+leaflet only); UI sources are prebuilt |
| apache/devlake | DEVLAKE (datainfra pack) | **DEVLAKE** + NO_I18N_PROBABLE | 36 | medium | 4,521 | named-tool correct; NO_I18N medium = review-queue candidate, not auto-outreach |
| sharkdp/bat | NOT_APPLICABLE | **NOT_APPLICABLE** | 18 | medium | 911 | correct after fixture fix (see below) |

The report records 6/7 hits against its original expected classes. Reclassifying
the seventh after seeing the result is a post-hoc label correction, not a
seventh success on an independent gold set. The table records the interpretation
from that run; independent labels and retained outputs are needed for a quality score.

## Speed

| repo | scan wall | files/sec |
|---|---|---|
| Stirling-PDF (7,992 files) | 6.41 s | 1,247 |
| apache/devlake (4,521 files) | 1.29 s | 3,505 |
| others (830–1,287 files) | 0.46–0.96 s | 1,341–1,980 |

## Baseline (same data, same machine)

`grep -rEl "i18next|react-intl|@tolgee|crowdin|vue-i18n"` over Stirling-PDF:
**6.45 s** vs scanner **6.41 s**. Comparable wall time, but grep answers only
"does a known token appear anywhere" — no classification, no coverage accounting,
no no-localization detection, no immutable evidence records, no second domain pack.

## Findings fixed during the bench

1. **Fixture false surfaces**: bat's `.vue`/`.svelte` syntax-highlight test
   fixtures produced phantom UI surfaces → `UNKNOWN`. Ext-derived surfaces are
   now limited to `.swift` (iOS); vue/svelte require manifest deps. bat then
   classifies NOT_APPLICABLE.
2. **Canonical rename**: `opral/monorepo` redirects to `opral/inlang`; the
   account record keys on the API canonical name (renames resolve, not split).
3. Scanner out dir name uses the API `full_name`; bench reads the emitted path.

## Known boundaries

- `reach` score component is 0 everywhere — issue/PR intent analysis not yet
  implemented (weight documented, not silently dropped).
- Universe discovery (GH Archive/BigQuery) not yet wired; `discover`
  subcommand covers partitioned live search only (10 req/min, 1,000/query cap,
  saturation is reported).
- Evidence strength for `medium` path globs (`locales/**` etc.) fires per
  directory family, not per file — cheap but coarse.

## Usage

```bash
cargo build --release --bin webfold-scanner
./target/release/webfold-scanner fetch <owner/repo> --dir .bench-cache
./target/release/webfold-scanner scan .bench-cache/<owner>__<repo> --packs packs --out evidence --meta <owner/repo>
./target/release/webfold-scanner discover --query "react i18n stars:>100 pushed:>2026-06-01" --max 200
```

Outputs per repo: `record.json` (classes + six-component scores + coverage +
meta), `evidence.jsonl` (immutable, detector-versioned), `brief.md`
(human review; `do_not_contact: true` by default).
