# Sources and pins (read 2026-11-12)

| item | location | pin | licence |
|---|---|---|---|
| OB-Code runner | github.com/openbenchmarks-labs/web-search-for-coding-agents | a4fc6411013b504385d035fa74f57fab9fd83940 | MIT |
| OB multi-turn company runner (registered only) | github.com/openbenchmarks-labs/multi-turn-company-search | d5398ca44d253d2a74a8f3ad859d75b9d2be782e | MIT |
| OB-Code-Websearch | huggingface.co/datasets/openbenchmarks/OB-Code-Websearch | aeab6af7ccde640c0540bcd36d50d9115f777093 (2026-08-25) | none declared |
| OB-Company-Websearch | huggingface.co/datasets/openbenchmarks/OB-Company-Websearch | e0c66acdd138f77a733ec53d93ca908e339a8295 (2026-08-25) | none declared |
| OB-News-Websearch | huggingface.co/datasets/openbenchmarks/OB-News-Websearch | cc30689f2664... (2026-11-11) | none declared |
| scrape-content-dataset-v1 | huggingface.co/datasets/firecrawl/scrape-content-dataset-v1 | aad2b002cd74147236ee6fb4fd7e2bcf28955c3c | MIT |
| benchmark-devdex | github.com/firecrawl/benchmark-devdex | 2118595750c971b6460f0674ecf6ca9390f1fc8c | MIT |
| benchmark-legal-retrieval | github.com/firecrawl/benchmark-legal-retrieval | eda276a85d31a6c3a554dba20b539ea3d6a111d5 | code MIT, data CC-BY-4.0 (data stays encrypted; not downloaded) |
| benchmark-fantasy | github.com/firecrawl/benchmark-fantasy | 0d584eb3d53b1c62212662437ad0764977809733 | MIT |
| benchmark-company-enrichment | github.com/firecrawl/benchmark-company-enrichment | 3aef8877551eda62dc9f7fd3d2ea84a043a84a32 | MIT |
| webfold binary | release build, `webfold v0.1.0` (prebuilt, copied, not rebuilt) | sha256 recorded in each `summary.json` env block | |
| python tools | trafilatura 2.3.1, readability-lxml 0.9, html2text 2025.4.15, tiktoken 0.14.0, lxml 6.1.3 (venv: `pip install trafilatura readability-lxml html2text tiktoken python-dotenv requests`) | | |

Note: the eval venv named in `bench/external-eval/README.md` (`/home/user/tools/evalvenv`) does not exist on this machine; a fresh venv with the versions above was used (deviation from the external-eval convention, which pinned trafilatura 2.0.0 for WebMainBench only; nothing here is compared with an external-eval number).
