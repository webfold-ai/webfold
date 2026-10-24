# Archived: the arti-backed `.onion` transport

`transport_tor.rs` is `TorFetcher`, the `FetchBackend` for `.onion` v3 URLs, exactly as it stood in `webfold-ee`
(`src/transport/tor.rs`, behind a `tor` feature). It is **not compiled**.

Why: it needs `arti-client` 0.27, whose `tor-dirmgr` pulls `rusqlite` 0.32 and so `libsqlite3-sys` 0.30. Cargo allows a
single crate with `links = "sqlite3"` in a dependency graph, and webfold itself uses `rusqlite` 0.40 (`libsqlite3-sys`
0.38). A crate that depends on both webfold and arti 0.27 cannot be locked at all, which is also why the repository's
`integrations/` package (which has its own `Cargo.toml` and `Cargo.lock`, outside the workspace) holds the other
Arti adapter, `integrations/src/fetch_tor.rs`.

The two adapters had diverged (about 300 differing lines) when the repositories were merged. This one is kept as the
reference for anyone reconciling them; the `Capability::Tor` variant and the `tor` feature were removed from the crate.
