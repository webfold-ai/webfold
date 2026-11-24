# Steel browser benchmark evidence

Steel is included as a browser/session comparison on T3 and T8. It is not
treated as a SERP parser or as a raw HTML converter peer. The pinned source is
steel-dev/steel-browser@2b41124d8e2953b0afe355c534e3c9aa71edae26.

The source documents three quick actions (/v1/scrape, /v1/screenshot and
/v1/pdf) and session access over Puppeteer/CDP. The matched T3 fixture is the
same local dynamic page used by the Firecrawl/Maxun work, with identical
viewport, Chromium executable, readiness condition, local asset bytes and
cold/warm policy. A timed run must include the Steel API and browser process,
not just the HTTP client.

The required run contract is:

1. Start the pinned Steel API with its declared local configuration.
2. Serve fixtures/t3_dynamic.html from the shared local fixture server.
3. Run a cold session workflow (create session, navigate, click, wait, extract)
   and a warm persistent-session workflow.
4. Check exact final status and IDs from fixtures/gold.json; retain timeout
   and error attempts in the denominator.
5. Run /v1/scrape, /v1/screenshot and /v1/pdf as separate T8 capability
   cases, recording bytes, latency and exit status.

The Steel repository is a TypeScript/Node service with Docker and browser
prerequisites. The task-local API was installed, built and run with Chromium;
the native DuckDB binding required a post-install rebuild. See REPORT.md for
the measured T3/T8 result and its whole-stack boundaries.

The measured local run used:

    npm ci --ignore-scripts --no-audit --no-fund
    npm rebuild duckdb
    npm run build -w api
    DEFAULT_TIMEZONE=Australia/Hobart CHROME_EXECUTABLE_PATH=/usr/bin/chromium +      DISABLE_CHROME_SANDBOX=true PORT=3310 npm run start -w api

Then run bench/scripts/run_t3.mjs and the three quick-action requests in REPORT.md.
