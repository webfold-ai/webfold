# Live View CDP interaction check

Build with `cargo build --locked -p webfold-view --features js-coroutines --example fixture_cdp`.
On a disposable isolated benchmark host, set VIEW_SERVER to the absolute path
of target/debug/examples/fixture_cdp and CHROMIUM to a Chromium executable.
Run `node benchmarks/live-view/probe.mjs` with Node 22 or newer. Additional
arguments are Chromium flags. The fixture server permits loopback only as a
test policy override. Never expose it to other users or production traffic.

The fixture requires a script mutation from SHELL to READY, a real CDP mouse
press/release, a second mutation to CLICKED, and exactly one main-document
request per iteration. Both engines reuse a target. Timings include CDP calls,
DOM polling and the local HTTP server. They exclude process and target creation.

## Local diagnostic run

local.jsonl records all six sequential trials per engine, Webfold first.
The server linked a cached debug webfold-view library from the local checkout
at 4e88dd0d31cc2a354b3ef29e796a04938fe5e0fc (artifact 698986dcebffb6b9).
It exercises the underlying engine and CDP, not the changed LivePage wrapper.
Chromium 158.0.8127.0 ran single-process with no zygote and its internal sandbox
disabled in the isolated test environment for this local HTML only. The harness
defaults retain the sandbox. Earlier attempts had GPU startup errors, timeouts
and stale DOM handles. The final harness retries stale document reads within
the same 18-second limit for both engines. This shared host was under memory
pressure. Results are suitable for functional diagnosis only, with no fleet
or release performance inference.
