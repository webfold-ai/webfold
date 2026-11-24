# Licence note: OB-Code

- Runner repo `openbenchmarks-labs/web-search-for-coding-agents`: MIT, "Copyright (c) 2026 OpenBenchmarks Labs" (LICENSE read at the pinned commit
  a4fc6411013b504385d035fa74f57fab9fd83940). We import `judge.py` and `tasks.py` and `search.py` unmodified from a download into the gitignored `data/runner/`;
  nothing of the runner is committed here, so no notice needs to travel with this repository; the notice is reproduced in the downloaded file.
- Datasets `openbenchmarks/OB-Code-Websearch` (30 rows) and `-Val` (55 rows): **no licence declared** (HF metadata `license: null`, no licence text on the card).
  Treated as all-rights-reserved: the rows are not committed; `fetch_dataset.sh` downloads them to `data/` with sha256 checks. Results files contain
  task ids, URLs, derived needle strings and counts only. The needle strings are derived from the rows' `gold_code` (short identifiers such as `API_BUSINESS_PARTNER`)
  and are listed in `results/<date>/per_page.json`; if the publisher objects, delete that field.
- Pages fetched from SAP, ServiceNow and Workday are third-party content: fetched to `data/pages/` (gitignored), not redistributed; `robots.txt` is honoured
  (SAP's community site disallows generic crawlers, so those 10 pages were not fetched).
