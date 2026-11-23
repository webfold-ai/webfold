# Local change to Ptyktos/transport @ 30fdaf7

`src/wire.rs`, two edits, and `src/edge_dns.rs`, one repair (30fdaf7 is the revision with the caller-User-Agent fix; the User-Agent behaviour is unchanged):

1. `write_request` builds the request (request line, User-Agent, headers, `Content-Length`, body) in one buffer and writes it once.
   Before, the request line, the User-Agent, and every header name, `": "`, value and CRLF were separate `write_all` calls:
   dozens of tiny segments per request.
2. `connect` sets `TCP_NODELAY` on plain TCP sockets (before the TLS handshake on the TLS path).
3. `edge_dns.rs` (compiled only with the unreachable `bind-edge-dns` feature) had three log calls that did not parse (`eprintln!(target: ...)` and a
   string that closed too early), so `rustfmt` could not read the crate and `cargo fmt --all -- --check` failed on it. They are `tracing::info!`/`tracing::debug!`
   calls, like the rest of the crate. No default build compiles this file. With `--features bind-edge-dns` the three calls type-check, but the
   file still does not build: it is written against a newer `hickory-proto` than the 0.24 the crate declares (`Message::metadata`, `Message::response`), and
   `discovery.rs` and `edge_verify.rs` need `hickory-resolver`, which is not a dependency.

Why: with Nagle on and a server that delays its ACK (Linux, default), the tail of a multi-segment request waits about 40 ms.
Measured on loopback against a plain `TcpListener` (`webfold-bench/bench/cdp-latency`): `Page.navigate` of a 0-row page 42.3 ms
before, 0.65 ms after; 2,000 rows 47.6 ms before, 5.0 ms after.

The same diff belongs upstream in Ptyktos/transport; delete this directory and the `[patch]` entry in `/Cargo.toml` when the pin
moves to a revision that has it. License as upstream (MIT OR Apache-2.0).

## hickory-proto 0.24 -> 0.26 (2026-11-22, advisory sweep)

`Cargo.toml` declares the optional `hickory-proto` at `0.26` (upstream Ptyktos/transport @ 30fdaf7 still says `0.24`). The dependency is reached only by the
`bind-edge-dns` feature, which does not build in either version (see change 3 above), so no default build compiles any hickory code; the bump removes
hickory-proto 0.24.4 (RUSTSEC-2026-0119 and the later hickory-proto advisories, patched in 0.26.2) from `Cargo.lock`. `edge_dns.rs` is written against the newer
API (`Message::metadata`, `Message::response`), which is the 0.26 shape.
