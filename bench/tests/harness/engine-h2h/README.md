# engine-h2h

Model-free engine head-to-head: webfold, Chrome, Moli and Lightpanda serving CDP on the same local fixture. Rust port of `bench/engine-h2h/run.py` (task definition, measurements and limits: `bench/engine-h2h/README.md`).

```
WEBFOLD_BIN=/path/to/webfold CHROME_BIN=/opt/pw-browsers/chromium-1194/chrome-linux/chrome \
MOLI_BIN=/path/to/moli LIGHTPANDA_BIN=/path/to/lightpanda \
  cargo run --release -p webfold-engine-h2h -- [--repeats 3] [--warm 40] [--workers 8] [--per-worker 10] [--engines webfold,chrome,moli,lightpanda] [--json out.json]
```

An engine whose variable is unset is skipped. Chrome is started with `--headless=new --no-sandbox` (needed as root). `ENGINE_H2H_LOGS=<dir>` keeps each engine's stderr in `<dir>/<engine>-<port>.log`.

Client and fixture follow `bench/cdp-latency`: raw CDP over `tokio-tungstenite`, one connection per concurrent worker; the fixture is a `std::net::TcpListener` that reads a request up to its blank line (it may arrive in several segments) and answers in ONE write with `TCP_NODELAY` (two writes cost a 40 ms Nagle / delayed-ACK stall). `/json/version` is fetched with HTTP/1.1 and `Connection: close`: Chrome drops HTTP/1.0 requests, and some engines do not close the socket despite `close`, so the response is read to its Content-Length.

## Parity with the Python original (2026-11-04, 4-core shared VM, 3 repeats, 40 warm, 8x10)

| engine | task failures, Python | task failures, Rust | warm median ms, Python | warm median ms, Rust |
|---|---|---|---|---|
| webfold | 0 of 363 | 0 of 363 (see note) | 70.1 | 67.4 |
| chrome | 0 of 363 | 0 of 363 | 157.6 | 114.4 |
| moli | 0 of 363 | 0 of 363 | 135.3 | 94.9 |
| lightpanda | 0 of 363 | 0 of 363 | 114.2 | 72.0 |

Python numbers match the recorded README table (webfold 70.7, chrome 164.7, moli 137.9, lightpanda 113.9). Ordering holds in both clients: webfold < Lightpanda, Moli < Chrome. In the Rust run Lightpanda (72) is nearly level with webfold (67) and ahead of Moli (95), because Python's `websockets` client added tens of ms per task to the other engines; compare engines within one client, not across.

Note: in one earlier all-engine Rust run, webfold failed 26 of 363 tasks (a connection reset mid-run in repeat 2, then connection refused: the server process went away). It did not recur in 21 further webfold repeats nor in the clean full run above; the cause was not captured (stderr logging was not on). Treat it as an unexplained, intermittent webfold or harness failure, not as parity.
