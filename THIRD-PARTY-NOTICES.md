# Third-party notices

## Liberation Fonts (bundled, subset)

`assets/fonts/webfold-*.ttf` are subsets of Liberation Fonts 2.1.5.

- Copyright (c) 2010 Google Corporation with Reserved Font Names Arimo, Tinos and Cousine.
- Copyright (c) 2012 Red Hat, Inc. with Reserved Font Name Liberation.
- License: SIL Open Font License, Version 1.1. Full text: `assets/fonts/OFL.txt`; how the
  subsets were made: `assets/fonts/README.md`.

The fonts are embedded in the binary behind the `bundled-fonts` cargo feature (default on);
build with `--no-default-features` (or without that feature) to exclude them. The Font Software
is not sold by itself; the OFL conditions (license text accompanies the fonts, no use of the
Reserved Font Names by the Modified Version, derivative remains under the OFL) are met by the
files and notices above.

## Lifted source files

The source files adapted from moli (`src/profile.rs`, `src/cookie_import/`, `src/cdp/live/eventsource.rs`) and
from agent-browser (`src/cdp/login.rs`), with the notices that travel with them, are listed in `NOTICE`.
`src/doctree/` is an adoption of the PageIndex document-tree design and its search-cost laws
(VectifyAI/PageIndex, MIT, https://github.com/VectifyAI/PageIndex); see `ATTRIBUTION.md`.

The desktop-lane crates (computer-use and AT-SPI), their `LICENSE-MIT` and the drumsd/tapflow notices moved with
the computer-use crates to webfold-ai/webfold-saas-api (crates/computer/, Orca item 267); their attribution moved
with them.

## Stored third-party data (not build inputs)

- `bench/demo/au-public-docs/`: Markdown, JSON and recording files converted from Australian Government
  documents: Federal Register of Legislation compilations and Australian Bureau of Statistics releases, sourced
  on 12 November 2026 under CC BY 4.0 (the Register's operator is named in `data/sources.json`). The
  per-document source URL, licence and attribution are in `bench/demo/au-public-docs/data/documents-meta.json`;
  the Register's terms as recorded on that date are in `bench/demo/au-public-docs/data/licence-snapshots/`.
  The Commonwealth Coat of Arms and third-party material are excluded from that licence.
- `tests/fixtures/` and `bench/`: captured web pages, documents and recorded benchmark outputs kept as test
  and benchmark data (for example a captured page under `tests/fixtures/review/repairs/empty-fresh1/`, OCR
  baselines under `bench/tests/pdf-extractors-v1/results/`, and the peer-harness results under
  `bench/results/`). They are data; their content is the work of their respective publishers.

Every locked dependency's licence is listed in `THIRD-PARTY-LICENSES.md`.
