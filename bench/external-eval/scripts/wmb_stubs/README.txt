Import-only stand-ins for optional dependencies of the WebMainBench toolkit (opendatalab/WebMainBench, commit
9d991bd) that are not installed in the scoring venv and cannot be downloaded. The toolkit's package __init__ imports
every extractor and metric eagerly, so these names must resolve for `webmainbench.metrics.MetricCalculator` and
`webmainbench.utils.html_cleaner` to import. None of them is called on the scored path:
  dotenv      config.py load_dotenv(): returns False (no .env is read; USE_LLM is forced off by the caller)
  openai      LLM-enhanced splitting client: raises if constructed (use_llm=False, never constructed)
  apted       table_TEDS tree edit distance: raises if used -> table_TEDS is NOT reported (the toolkit falls back
              to a non-TEDS distance internally; that fallback is not the published metric)
  jsonlines   toolkit DataLoader/DataSaver: raises if used (the harness reads the JSONL itself)
  torch, magic_html, resiliparse   other extractors' imports: raise if used (those extractors are not run)
Appended to sys.path AFTER the venv, so an installed real package always wins.
