# Local change to Ptyktos/transport @ 7d18e36

`src/wire.rs`, two edits, nothing else:

1. `write_request` builds the request (request line, headers, `Content-Length`, body) in one buffer and writes it once.
   Before, the request line, the User-Agent, and every header name, `": "`, value and CRLF were separate `write_all`
   calls: dozens of tiny segments per request.
2. `connect` sets `TCP_NODELAY` on plain TCP sockets (before the TLS handshake on the TLS path).

Why: with Nagle on and a server that delays its ACK (Linux, default), the tail of a multi-segment request waits about
40 ms. Measured on loopback against a plain `TcpListener`: `Page.navigate` of a 0-row page 42.3 ms before, 0.65 ms after;
2,000 rows 47.6 ms before, 5.0 ms after (`webfold-bench/bench/cdp-latency`).

The same diff belongs upstream in Ptyktos/transport; delete this directory and the `[patch]` entry in `/Cargo.toml` when
the pin moves to a revision that has it. License as upstream (MIT OR Apache-2.0).
