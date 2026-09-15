# Steel versus Webfold: bounded browser-track report

Status: **MEASURED T3/T8; whole-stack cost and memory open**.

The pinned [Steel source](https://github.com/steel-dev/steel-browser/tree/2b41124d8e2953b0afe355c534e3c9aa71edae26)
exposes a browser API and session/CDP workflow. The
task-local API was installed and built at the pinned revision; DuckDB's native
binding needed a normal post-install rebuild. A local Steel server was then
started with Chromium and the shared dynamic fixture. The final run fixed
DEFAULT_TIMEZONE to Australia/Hobart so timezone discovery was not part of the
timed path.

| Check | Result | Evidence |
|---|---|---|
| Pinned source | READY | steel-dev/steel-browser@2b41124d8e2953b0afe355c534e3c9aa71edae26 |
| Quick-action contract | READY | /v1/scrape, /v1/screenshot, /v1/pdf in pinned README |
| Session/CDP contract | READY | /v1/sessions and Puppeteer/CDP integration in pinned README |
| Shared dynamic fixture | READY | fixtures/t3_dynamic.html and fixtures/gold.json |
| API dependency install | READY | task-local API dependencies and native DuckDB binding installed; see raw/source-inventory.txt |
| T3 cold browser workflow | MEASURED | 5/5 exact Page 2 and IDs; median 1,542.52 ms, p95 1,931.75 ms |
| T3 warm persistent browser workflow | MEASURED | 5/5 exact Page 2 and IDs; median 204.65 ms, max 359.30 ms |
| T8 scrape quick action | MEASURED | HTTP 200; 2,246 HTML bytes; client wall/RSS 0.18 s / 11,952 KiB |
| T8 screenshot quick action | MEASURED | HTTP 200; 29,075 bytes; client wall/RSS 0.18 s / 12,072 KiB |
| T8 PDF quick action | MEASURED | HTTP 200; 21,095 bytes; client wall/RSS 0.23 s / 12,176 KiB |

The T3 result is a matched browser workflow observation, not an all-front
winner: the server was already running, the metric includes API/session and
browser work but not server startup, and client RSS is not whole-stack
process-tree or cgroup peak. Monetary cost and an independent dynamic-content
gold set remain open.
