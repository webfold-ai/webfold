# Local change to Ptyktos/transport @ 30fdaf7

`src/wire.rs`, two edits, nothing else (30fdaf7 is the revision with the caller-User-Agent fix; the User-Agent behaviour is unchanged):

1. `write_request` builds the request (request line, User-Agent, headers, `Content-Length`, body) in one buffer and writes it once.
   Before, the request line, the User-Agent, and every header name, `": "`, value and CRLF were separate `write_all` calls:
   dozens of tiny segments per request.
2. `connect` sets `TCP_NODELAY` on plain TCP sockets (before the TLS handshake on the TLS path).

Why: with Nagle on and a server that delays its ACK (Linux, default), the tail of a multi-segment request waits about 40 ms.
Measured on loopback against a plain `TcpListener` (`webfold-bench/bench/cdp-latency`): `Page.navigate` of a 0-row page 42.3 ms
before, 0.65 ms after; 2,000 rows 47.6 ms before, 5.0 ms after.

The same diff belongs upstream in Ptyktos/transport; delete this directory and the `[patch]` entry in `/Cargo.toml` when the pin
moves to a revision that has it. License as upstream (MIT OR Apache-2.0).
