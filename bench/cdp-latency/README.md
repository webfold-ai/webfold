# cdp-latency

Per-command latency of a CDP server over one raw WebSocket, in Rust, with no client library in the way.

```
cargo run --release -- <server-binary> [--repeats 30] [--json out.json]
```

Starts `<server-binary> headless serve <port>`, serves generated table pages (0 to 8,000 rows) from a loopback fixture server, and times each command on its own. It exists to separate the engine's cost from a client library's: Python Playwright adds about 5 ms to every call, which is how an engine that answers in 0.2 ms looks slow.

**Run.** 2026-11-04, 30 repeats, idle 4-core VM, webfold at `claude/totp-secrets` (`results/cdp-latency-2026-11-04.json`), medians:

| command | ms |
|---|---:|
| `Target.createTarget` | 0.45 |
| `Page.navigate`, 0 / 100 rows | 0.64 / 0.75 |
| `Page.navigate`, 2,000 rows (78 KB) | 4.80 |
| `Page.navigate`, 8,000 rows (311 KB) | 18.7 |
| `Runtime.evaluate 1+1` (any of those pages) | 0.20 to 0.57 |
| `Runtime.evaluate`, read 8,000 cells | 12.1 |
| `DOM.getDocument`, depth -1, 8,000 rows | 250 |
| `Target.closeTarget` | 16.7 |

**What it found.** Before the fixes, a 0-row navigation cost 42 ms and a 2,000-row one 48 ms. The floor was the HTTP client in the pinned `transport` crate writing every header with its own `write_all` on a socket without `TCP_NODELAY`, so Nagle plus the server's delayed ACK held each request back about 40 ms (fixed in `bench/webfold/third_party/transport`, see its `PATCH.md`). Above the floor, the script scan in `install_document` and a whole-tree walk for iframes before every command grew with the page; both are fixed. What remains: building the DOM costs about 2 µs per element, `closeTarget` takes 17 ms, and `DOM.getDocument` with full depth takes 250 ms on 8,000 rows.

**Limits.** One fixture shape (a table), loopback, one connection, no scripts on the pages, and the fixture server answers on a keep-alive connection with `TCP_NODELAY`, which a remote server may not. It measures webfold only; there is no Chrome arm because Chrome's numbers here would include a process the engine-h2h lane already measures.
