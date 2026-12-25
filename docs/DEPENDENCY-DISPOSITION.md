# Dependency disposition: the native/view surface

Status: first full pass, Orca item 422. Base: `origin/main` d0fecaad.

Scope: every **direct** external crate the `native` and `view` surfaces pull in, plus the
transitive stacks that were named for a decision (the lakehouse stack, SQLite, the
cookie-import crypto, the coroutine crate). The full transitive inventory is the lockfile and
the SBOM; this table is where each one that we choose to depend on gets a verdict, so nothing
is grandfathered.

Legend. **HOUSE** means it is one of our own crates (apeiron, wirefold, iotadb,
iotadb-catalog, kleis, transport, superdocuments, transcode, ruler, webfold-auth) and stays by
definition. **KEEP** means it stays with the reason recorded. **REPLACE** means a house face
exists and the crate must move to it. **DELETE** means it goes with no replacement.

These consumer-boundary moves are landed:

- the lakehouse stack leaves `native` for its own non-default `sink` feature;
- the Chrome/Firefox cookie-store import leaves `native` for non-default `cookie-import`, and its
  SQLite reader is now iotadb's read-only SQLite reader instead of a bundled SQLite C build;
- `corosensei` leaves `native` for `js-coroutines`; the package default enables it so the CLI
  binaries ship with it, while a `--no-default-features` build carries no stackful-coroutine runtime.

## The house stack (by definition)

| Crate | What we use it for |
|---|---|
| `apeiron` | The hash map (`map::hashtrinity::Table`), the algebra/order-free folds, crypto primitives (`crypto::{aes, chacha, keccak, sha256}`), numeric kernels |
| `wirefold` | Serialization/codec, syntax surfaces, `Error`, `Validate`, `Table` |
| `iotadb` | The durable row/posting store; and now the read-only SQLite file reader (`iotadb::sqlite`) |
| `iotadb-bm25` | The one BM25 formula |
| `kleis` | Sealed secrets, TOTP keys |
| `transport` | The native HTTP client (pooled, redirects, cookies, retries, system-CA TLS) |
| `superdocuments` | Document conversion (DOCX/PPTX/XLSX/ODF/EPUB/RTF), and `sheetfold` through its workspace |
| `transcode` | Media probing/decoding |
| `ruler` | The text ruler used by layout |
| `webfold-auth` | Platform sign-in (device grant) and bearer tokens |

Note: `glossa` and `servelet-*` are house crates in the wider workspace/transitive dependency
graph (not direct `[dependencies]` of `webfold`'s root `Cargo.toml`).

## The house serialisation rule (Orca item 786)

**No first-party member crate's manifest declares `serde` or `serde_json`.** The house's
serialisation crate is `wirefold` (codec, syntax surfaces, `Error`, `Validate`), built on
apeiron, and every substrate crate shares it. The rule is mechanical: `tools/webfold/check.sh`
runs `tools/webfold/no_serde_gate.py`, which reads every workspace member's manifest
(`[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`, and the same three under
`[target.<cfg>]`), fails on a declaration of either crate - by key or by a `package = "..."`
rename, inherited or not - and names the crate and the table it was found in.

The workspace's own table (`[workspace.dependencies]`) is checked with it: an entry no member
inherits has nothing to be there for and must go. `serde` and `serde_json` stay in it because
`webfold-auth` and `webfold-seo` inherit them. Those two, and the four other crates that declare
serde in their own manifests, carry a written exception in `tools/webfold/serde_exceptions.txt`,
each with its reason and the count of source files that name serde in that crate. They predate
the rule: the engine's serde use is the ecosystem boundary (JSON values, configs, CDP and report
shapes) that the table below records as KEEP, and moving it onto wirefold is its own lane.

`disclosure-lookup` is the first crate to move: its JSON goes through wirefold's codec and syntax
surfaces, and its manifest declares neither crate.

## Direct dependencies with a verdict

| Crate | What we use it for | House alternative | Verdict |
|---|---|---|---|
| `tokio` | The async runtime, timers, fs, net, process | none (apeiron is sync) | KEEP: it is the runtime every async face runs on |
| `serde`, `serde_json` | Derive/serialize at the wire and config boundary | wirefold codec covers typed codecs, but serde is the ecosystem boundary (JSON values, configs) | KEEP: reason recorded; the crates that declare it carry a written exception (`tools/webfold/serde_exceptions.txt`) and a new crate may not |
| `serde_yaml` (package `serde_norway` 0.9) | YAML parsing for scanner fingerprint packs (`crates/webfold-seo/src/scanner`) | wirefold syntax has no YAML parser; maintained fork replacing unmaintained `serde_yaml` (RUSTSEC-2024-0449) | KEEP: reason recorded |
| `futures-util` | Stream/sink combinators, `join_all` | none | KEEP |
| `async-trait` | `Sink`, `FetchBackend` and other async traits | none | KEEP |
| `chrono` | RFC 3339 timestamps (`news_crawl`, `webfold_mcp/capture`, `warc`, `sinks`) | none in house stack | KEEP: one date stack, revisit with jiff |
| `uuid` | WARC record ids, citation ids | apeiron has no uuid face | KEEP |
| `anyhow` | Error context at the application boundary | wirefold `Error` is the typed library error | KEEP: application-layer only |
| `regex` | User-supplied patterns (`workflow` `$regex`) | apeiron `tregex` works over `Term`s, not arbitrary user regex | KEEP: a real regex engine is needed for arbitrary patterns |
| `similar` | Text diff (`diff.rs`, report diffs) | none | KEEP |
| `walkdir` | Directory walks (scanner, folder index) | std `read_dir` recursion | KEEP: small, no house face |
| `memchr` | Byte search in the extraction hot loop | std `iter().position()` | KEEP: performance-critical, no house face |
| `memmap2` | Memory-mapped folder index | none | KEEP |
| `unicode-bidi`, `unicode-linebreak`, `unicode-width` | Bidi, line breaking, display width (layout/render) | none | KEEP: the Unicode data is the value |
| `url` | WHATWG URL parsing everywhere | none | KEEP |
| `flate2` | gzip (archives, arXiv responses) | none | KEEP |
| `tar` | Archive extraction (arXiv, scanner) | none | KEEP |
| `zip` | Archive extraction (EPUB/Office paths) | superdocuments owns the document side; the archive reader is still needed | KEEP |
| `quick-xml` | XML (EPUB, OAI-PMH) | wirefold syntax is not an XML parser | KEEP |
| `encoding_rs` | WHATWG label decoding (headless, CDP form input, charset) | none | KEEP |
| `libc` | Effective uid of the process, raw sockets | std covers neither | KEEP |
| `landlock` | The optional kernel sandbox (`sandbox` feature) | none | KEEP: optional, off by default |
| `rustls`, `tokio-rustls`, `rustls-pki-types`, `rustls-native-certs` | Certificate-chain inspection and the TLS types under `transport` | the house crypto face has no TLS stack | KEEP: reason recorded |
| `sha2` | Content hashes (citation ids, CSP, auth stores, MCP dataset hash) | `apeiron::crypto::sha256` | REPLACE: one SHA-256, the house one (this PR temporarily moves `webfold_mcp/dataset.rs` from `ring` to `sha2` so `ring` can leave `native` for `cookie-import`; all `sha2` call sites migrate to `apeiron::crypto::sha256` together) |
| `tokio-tungstenite` | The CDP WebSocket server, browser acquisition | servelet-h1 is HTTP only | KEEP: reason recorded |
| `corosensei` | Stackful coroutines for suspending generators/`await` in the page-script interpreter (`cdp/pw/coro.rs`) | apeiron has no coroutine face; a WASM boundary cannot preserve Rust frames | KEEP behind `js-coroutines` (out of `native`; in the package default so the CLI binaries have it, and excluded again by `--no-default-features`); revisit if apeiron grows a coroutine face |
| `sheetfold` (renamed from `calamine`) | Workbook reading | arrives through `superdocuments` | HOUSE (through superdocuments) |
| `ring` | AES-256-GCM for Chrome `v10`/`v20` cookie values | `apeiron::crypto` has AES-128 block, ChaCha20-Poly1305, not AES-GCM | REPLACE with the house crypto face once it has AES-GCM; behind `cookie-import` until then |
| `aes` | AES-128-CBC for Chrome `v10`/`v11` cookie values | `apeiron::crypto::aes` | REPLACE |
| `cbc` | CBC mode for the same values | the house crypto face | REPLACE |
| `pbkdf2` | PBKDF2-HMAC-SHA1 key derivation | the house crypto face has no PBKDF2 | REPLACE |
| `hmac` | HMAC-SHA1 inside PBKDF2 | the house crypto face has no HMAC | REPLACE |
| `sha1` | SHA-1 inside PBKDF2 | the house crypto face has no SHA-1 | REPLACE |
| `parquet` | The Parquet sink and reading workflow artifacts | iotadb-catalog + iotadb's lake face | REPLACE: moved to the `sink` feature now, deleted when the lake face covers it |
| `iceberg`, `iceberg-catalog-rest` | The Iceberg sink and REST catalog | iotadb-catalog + iotadb's lake face | REPLACE: moved to the `sink` feature now |
| `arrow-array`, `arrow-schema` | Arrow types for the sinks | iotadb-catalog + iotadb's lake face | REPLACE: moved to the `sink` feature now |

Dev-only: `zip`, `tokio-tungstenite`, `futures-util` (test fixtures) stay.

## Removed in this PR

| Crate | Former role | Replaced by | Verdict |
|---|---|---|---|
| `rusqlite` (with `bundled` SQLite) | Reading Chrome/Firefox cookie stores | `iotadb::sqlite` (read-only, WAL-aware, zero dependencies; behind `cookie-import`) | DELETE: removed from `Cargo.toml` and `Cargo.lock` in this PR |

## The named transitive stacks

| Stack | What pulls it | Disposition |
|---|---|---|
| `rusqlite` → `libsqlite3-sys` → `sqlite-wasm-rs` → `rsqlite-vfs` | cookie import | DELETE: the bundled SQLite C build is gone; iotadb's Rust reader is used instead |
| `iceberg`, `iceberg-catalog-rest`, `parquet`, `arrow-*` | the sinks | REPLACE: out of `native`, behind `sink`; the end state is iotadb-catalog + the iotadb lake face |
| `hyper`, `h2`, `http`, `httparse`, … | `transport` | HOUSE: owned by transport |
| `rustls`, `ring`/`aws-lc-rs` | TLS under transport | KEEP: no house TLS |
| `zstd-sys`, `flate2` C bits | compression | KEEP: no house face |
| `corosensei` | the page-script interpreter | KEEP with the reason above |

## Feature boundary

- `sink`: the lakehouse writers and their crates. **Not** in `native`, not in `default`.
- `cookie-import`: iotadb's SQLite reader and the cookie decryptors. **Not** in `native`, not in
  `default`.
- `js-coroutines`: `corosensei` stackful coroutines for suspending JS `yield`/`await`. **In** the
  package default (the CLI binaries ship with it); **not** in `native`; excluded by
  `--no-default-features`.

A build of `webfold --no-default-features --features native,view` therefore contains no SQLite, no
lakehouse stack, no cookie-import code, and no `corosensei`. A build of
`webfold --no-default-features` keeps `fetch`, local search (`crawl_index`, `folder`,
`folder_ix`, `postings`, `rrf`), and `warc` / `citation` with zero engine modules (`a11y`,
`cdp`, `engine`, `layout`, `render`, `pdf_out`, `view`).

## Known graph cost

`iotadb` (enabled only by `cookie-import`) pins `transport` at 52d413a while webfold pins
da83e13b, so enabling that feature resolves two `transport` SourceIds (and iotadb's tree brings
its own `wirefold`/`apeiron` revs). Orca item 426 is the one-source convergence; this feature
does not enable itself by default, so the default graph is unchanged.
