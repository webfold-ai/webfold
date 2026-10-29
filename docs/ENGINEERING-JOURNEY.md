# Engineering journey: from 14% to a measured, stress-tested CDP engine

A record of what was tried, what was believed, what was measured and what turned out wrong, for the work on branch
`claude/totp-secrets` (PR #113 and webfold-bench#27), 2026-10-25 to 2026-10-29. It follows the repository's evidence rule: a number is
stated with the command that produced it, and a belief with no measurement is labelled a hypothesis.

Companion files: `LEXBENCH-RESULTS.md` (compatibility detail), `CHROMIUM-HEADLESS-GAP.md` (what is still missing, measured),
`webfold-bench/bench/engine-h2h/README.md` (performance), `webfold-bench/tests/net-chaos/README.md` (network robustness).

## 1. Yardstick and method

* **Lexbench** (1,928 attempts: 1,740 protocol/driver compatibility and 188 web-platform workflow attempts; the scorecard tallies 1,740 and
  64 of the 188, and every attempt in `results.jsonl` passes) drives an engine through 18 subsets covering these client libraries: Playwright, Puppeteer, Selenium, chromedp, chromiumoxide, rod, ferrum,
  pydoll, cdp-use, chrome-remote-interface, Stagehand, agent-browser, chrome-devtools-mcp and raw CDP. Chrome is the reference.
* Loop: run, read the failing task's raw CDP exchange, find what the client expected, implement it in the in-tree interpreter
  (`src/cdp/pw`, no V8), rerun that subset, then a full run. Runs are numbered `full_webfoldN`.
* Rules held throughout: lift existing code where licences allow (Moli's SSE decoder, agent-browser's login flow; attributions in
  `THIRD-PARTY-NOTICES.md` and `NOTICE`), add no new dependencies where avoidable, never claim a security or performance property that was
  not measured.

## 2. Compatibility results

| Run | Result | What closed the gap |
|---|---|---|
| PR opened | 14.4% | persistent per-page world, script execution |
| `full_webfold10` | 91.6% | fetch/XHR, events, storage, Playwright and Puppeteer session handling |
| `full_webfold14` | 99.79% | chromedp, chromiumoxide and rod specifics, Fetch response stage, debugger |
| `full_webfold15` | 99.9% (1926/1928) | WebSocket/EventSource, DOM events, profiler |
| `full_webfold16` | 100% (1928/1928) | `restartFrame`, service workers |
| `full_webfold18` | **1928/1928** (every attempt `pass` in `results.jsonl`) | final binary: includes the later breakpoints, CSP, service-worker push/sync and network fixes |

Published comparison figures for the same suite: Chrome 100%, Moli 80.2%, Lightpanda 61.4% (from the suite's own results, not
re-measured here). What this does and does not show: webfold satisfies those 18 libraries' expectations on this task set. It says
nothing about arbitrary websites, rendering fidelity, security or performance.

Client-specific lessons worth keeping: chromedp needs the auto-attached session adopted, not a new one per attach; Playwright's
`newCDPSession` needs a unique extra session only when the base session is already used; Puppeteer's bootstrap needs tab targets;
chromiumoxide needs `extraFields`; rod sends `"\r"` for Enter.

## 3. Features built

Interpreter and page model: persistent per-page world, inline/external/dynamic scripts, timers, microtasks, promises as objects,
`document.open/write/close`, constructed stylesheets, the `HTML*Element` interface globals.

CDP: a debugger (pause, step, `restartFrame`, `evaluateOnCallFrame`, `setVariableValue`, breakpoints by line and URL,
`continueToLocation`) built on a per-connection message hub so a paused interpreter keeps answering its own connection; `Fetch`
interception at request, response and auth stages; `ServiceWorker` domain; `Profiler` and `Tracing`; DOM events; accessibility and
`DOMSnapshot` improvements; permissions; per-context storage partitions; Chrome-style `/json/*` discovery.

Network and security: WebSocket and EventSource (threads polled between tasks; lenient `HTTP/1.0 101` handshake), service workers
(fetch, push, sync, messages, persistence with `--profile`), Content-Security-Policy (nonces, sha256/384/512, host sources,
`strict-dynamic`).

Product surface: generic sign-in (`webfold login`, MCP `webfold_login`), kleis-sealed TOTP, persistent profiles with locked atomic writes.

## 4. Hypotheses and outcomes

| # | Hypothesis | Test | Outcome |
|---|---|---|---|
| H1 | An in-tree interpreter can satisfy mainstream driver libraries without V8 | Lexbench | **Confirmed** on that suite (1928/1928) |
| H2 | WebSocket and EventSource survive hostile networks without hanging the page or CDP connection | `net-chaos`, 28 checks, faultbox latency/reset/timeout/bandwidth | **Confirmed after one fix**: `close()` while CONNECTING was ignored. Test found a second bug in faultbox itself |
| H3 | Webfold is cheaper per task than Chrome and competitive with the other lightweight engines | `engine-h2h`, one fixture, 3 repeats | **Supported on that fixture** (section 5) |
| H4 | Task latency is dominated by interpretation | phase timing of each CDP call | **Refuted.** About 40 ms of each reply was a delayed-ACK wait (no `TCP_NODELAY`); fixing it cut the warm task from 196 ms to 71 ms |
| H5 | Concurrent CDP connections are safe | 8 connections x 10 tasks | **Refuted, then fixed.** The engine lends one network context at a time and two connections swapped it, failing a page `fetch` as offline roughly one task in thirty |
| H6 | Page requests are independent of the server's keep-alive behaviour | HTTP/1.1 keep-alive fixture | **Refuted, then fixed.** The transport pools sockets process-wide and a socket belongs to the runtime that opened it, so reusing one from another runtime waited out its timeout |
| H7 | CSP, service workers, breakpoints are secure / correct | no security test exists | **Untested.** Only behaviours the suites drive are known; no adversarial CSP or worker-isolation test has been written |

## 5. Performance (model-free)

`bench/engine-h2h`: webfold, Chrome (chromium-1194), Moli 1.1.19 and Lightpanda 1.1.0-nightly.11275 serving CDP on one local page that
builds 200 rows, fetches JSON and runs six feature probes; every task asserts the result. 3 repeats, medians, 40 warm tasks, 8 workers x
10 tasks (each worker with its own connection), shared 4-core VM, 2026-10-29.

| engine | cold start ms | first task ms | warm median ms | warm p95 ms | concurrent tasks/s | RSS MB | CPU s | failed |
|---|---|---|---|---|---|---|---|---|
| webfold | 8 | 73 | 70.7 | 74.1 | 106.6 | 30 | 0.8 | 0 / 363 |
| chrome | 240 | 201 | 164.7 | 179.0 | 12.1 | 724 | 12.1 | 0 / 363 |
| moli | 7 | 149 | 137.9 | 146.3 | 32.1 | 88 | 6.7 | 0 / 363 |
| lightpanda | 23 | 115 | 113.9 | 119.9 | 65.1 | 31 | 1.4 | 0 / 363 |

Limits that matter: the page has a 60 ms timer, so no engine can finish faster than about 60 ms; one fixture says nothing about real
sites; RSS and CPU are summed over the process tree after the run, not peaks; Lightpanda failed 210 of 363 tasks when all workers
shared one connection and passes with one connection per worker. Earlier numbers in this journey (196 ms, 2.3 tasks/s with failures)
were real measurements of real bugs, not harness noise.

## 6. Stability

Found by the benchmark lanes and fixed (all with `a3ca530` unless noted): `TCP_NODELAY` on CDP connections; one shared network runtime
for page requests, navigation and EventSource; the lent network context held per command (it waits at most 1.5 s, so a long command such
as a paused debugger does not freeze other connections, which then run unprotected as before); `WebSocket.close()` while CONNECTING.
Regression tests: a keep-alive server test, a close-while-connecting test, and two local-server tests made robust to a request arriving
in several writes. Library tests: 1,464 pass.

Known stability gaps: the transport still pools connections process-wide (page and navigation requests send `Connection: close` to keep
most traffic out of it); a debugger pause holds its slot for up to 120 s; there is no soak test longer than a few minutes.

## 7. QA state, stated plainly

* Green: library tests (1,464), the Lexbench run above, `net-chaos` 28/28, `engine-h2h` 0 failures.
* **Red and not triaged:** about 40 tests in the `tests/cdp_*`, `a11y_css_cascade` and `real_world_stress` integration targets, plus the
  tests that launch Chromium (none is installed in the development sandbox). `cdp_dom` fails identically before the latest commit. Some
  are recorded exchanges that predate behaviour changed on this branch (for example `exceptionDetails` is no longer sent as null).
  Triaging them is the first QA task.
* CI: every job on PR #113 and webfold-bench#27 fails within seconds of starting, before tests run. Three jobs on the bench PR
  ("committed evidence reproduces", "warc_compare smoke", "dark-web absorption chain verification") were already red before this work; job logs
  returned 404 so the cause is unknown.
* Mistakes made on the way, kept so they are not repeated: worktree sub-agents started from an old commit and had to be reset; a disk
  allowance ran out mid-build (artefacts are now cleaned); `pkill -f` matched its own shell twice; a first Lexbench confirmation ran a
  stale binary copy (`full_webfold17`, since superseded by `full_webfold18`); several fixes were first verified against a harness bug rather
  than the engine (backlog 5 in the Python fixture, a server that ignored `Connection: close`).

## 8. Developer experience

Bench runner: fixed CDP port, its own binary copy, sanitised run ids, `--subset` and `--task` for a single failing task, a
per-attempt `results.jsonl` with CDP call and error counts. Profiles: `--profile DIR` for cookies, storage and service workers. Probes
you can rerun: `tests/cdp-coverage/probe.py` and `platform_probe.py`. Debugging recipe that found the two hardest bugs: `strace -f -e
trace=sendto,recvfrom` on the server plus a byte-level TCP tap, and `gdb -batch -ex 'thread apply all bt'` to show every thread parked
(which pointed at a lost wakeup rather than a busy loop).

## 9. Related repositories

### ptyktos-qa

A Rust QA toolkit: visual regression (pixel diff with anti-aliasing filter, content-addressed per-branch baselines, accept/reject CLI, HTML
report, JUnit, hashed evidence bundle), a deterministic accessibility audit, a feature-flag evaluator and an API-mock replayer. Its
capture backends are webfold's in-process renderer (`webfold::render::render_page`) and any CDP endpoint. Its `CLAIMS.md` ledger
(each claim carries a required evidence grade, withdrawn claims stay listed) is the model this repository's `DOD-REGISTER.md` follows.

Assessment, from reading its README, `CLAIMS.md` and layout (the `agent/`, `gateway/`, `fraud/` modules were not reviewed):

* **Do not merge it into webfold.** It consumes webfold through a pinned git rev, already has its own claims ledger and benchmarks, and
  most of it (flags, gateway, replay, fraud) is unrelated to a browser engine. Merging would move that surface under webfold's licence and CI.
* **Fuse the part that overlaps**: `webfold.auditAccessibility` and ptyktos-qa's rendered audit are two implementations of one idea;
  pick one home. Its visual diff is the piece webfold lacks and the gap analysis needs.
* **Use it as the rendering-gap harness.** Its README says "not yet run against a real Chromium (none available in the sandbox)"; a
  Chromium is available here. Concrete next step: bump its webfold pin (its README still says webfold has no flexbox, grid or floats, which
  `DOD-REGISTER.md` G1 contradicts for the gated fixtures), point its `cdp` backend at Chrome and at `webfold headless serve`, and record the
  per-page diff percentages. That produces the pixel-level number section 3 of `CHROMIUM-HEADLESS-GAP.md` says does not exist. Not done in this session.

### web-agents-marketing

Buyer and investor material. Its rule is that every number links to a result file in a bench repo and an unlinked number is removed.
Items that follow from this work, **proposed and not applied** (that repository was not modified):

* New quotable results with result files: Lexbench `full_webfold18` (1928/1928, with the "one suite, one binary" caveat), the `engine-h2h`
  table, `net-chaos` 28/28.
* Stale statements to correct: `WEBFOLD-INVENTORY-2026-10-12.md` says `Page.printToPDF` is unsupported (it is answered now) and that the
  screenshot renderer has "no images, gradients or border-radius" (`RENDER.md` lists all three as painted); it lists Lightpanda as "NOT RUN"
  (measured here, on one fixture); the primer's "do not claim it runs every SPA" is still right and should gain the specific gaps in
  `CHROMIUM-HEADLESS-GAP.md` (no `BigInt`, `Worker`, `WebAssembly`, canvas).
* Claims to keep out until measured: any security statement about CSP or service workers (H7), any rendering-fidelity statement relative to Chrome.

## 10. Open items, in order

1. Triage the red integration tests; regenerate recordings that encode superseded behaviour.
2. Find out why CI fails at startup and why the three bench checks are red (needs the job logs).
3. Work the list in `CHROMIUM-HEADLESS-GAP.md` section 4.
4. Pixel-diff corpus through ptyktos-qa against Chrome.
5. A soak test (hours, many connections) and an adversarial CSP/service-worker test before any security claim.
