# net-chaos

Network robustness lane: webfold's WebSocket and EventSource under [faultbox](https://github.com/webfold-ai/faultbox) toxics.
Rust port of the former `bench/tests/net-chaos/run.py` (the Python original is deleted; see "Parity").

```
cargo build --release -p net-chaos
WEBFOLD_BIN=path/to/webfold FAULTBOX_BIN=path/to/faultbox target/release/net-chaos
```

No Python and no `websockets` package. The lane starts its own page server (with the EventSource endpoint), a WebSocket echo
server, two faultbox proxies and a webfold, drives the page over CDP and exits non-zero if any check fails (28 checks).

| Scenario | Toxic | Asserted |
|---|---|---|
| latency | `latency` 400 ms | handshake and echo complete, late, with no error or close |
| reset | `reset_peer` | `error` then unclean close 1006, never `open`, readyState CLOSED, CDP stays responsive; a new socket works once removed |
| stall | `timeout` 1.5 s | other CDP commands answer meanwhile; the socket ends instead of hanging |
| slow handshake | `latency` 3 s | stays CONNECTING; `close()` while CONNECTING ends it |
| bandwidth | `bandwidth` 1 KB/s | a 2000-byte echo completes |
| EventSource | `reset_peer` | the server ends each stream and the browser reconnects; failed reconnects raise `error` while readyState stays CONNECTING; after removal it resumes with `Last-Event-ID`, ids stay monotonic; `close()` gives CLOSED |
| CDP events | | `Network.webSocket*` and `eventSourceMessageReceived` are emitted |

Faultbox applies its toxic stack to connections opened after the toxic is added, so each scenario opens a new socket or stream.
**The faultbox binary must include the proxy forwarding fix** (webfold-ai/faultbox `470320c`; at `ae0b6ee` the proxy forwards nothing and
every echo check would be vacuous). Build it with `CARGO_TARGET_DIR=<dir> cargo build --release -p faultbox-cli` in the faultbox checkout.

First run found a webfold bug (`close()` while CONNECTING was ignored until the handshake finished), fixed with a unit test.

## Parity

Same 28 check names, same order. Run on 2026-11-04 against webfold 150.0.7871.49 and faultbox `13a4e06`: the Python original and this
port both gave 28/28, and their sorted PASS/FAIL lines are identical.

## Not covered

Only webfold is driven (no Chrome comparison). Timings (e.g. "late" means at least 0.35 s for a 400 ms toxic) are wall-clock and
can flake on a heavily loaded machine. The page server sends `Connection: close` on every response; the Python original used
keep-alive for the page, which no check depends on.
