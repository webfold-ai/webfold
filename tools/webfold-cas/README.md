# Webfold CAS source-object transport

Native Rust utility using the pinned DASL and iroh-car libraries. The unit of
transport is an existing immutable source shard, not an individual domain.
Nothing replaces the existing crawl, entity, or RDF indexes.

```sh
cargo test --manifest-path tools/webfold-cas/Cargo.toml
cargo run --manifest-path tools/webfold-cas/Cargo.toml -- pack source/shard.gz private shard.gz shard.car
cargo run --manifest-path tools/webfold-cas/Cargo.toml -- verify source/shard.gz private ROOT_CID shard.car
cargo run --manifest-path tools/webfold-cas/Cargo.toml -- unpack source/shard.gz private ROOT_CID shard.car restored.gz
```

Each CARv1 contains one DRISL root of schema webfold.source-object.v1
(source_key, scope, bytes, content CID) and one raw block of exact source bytes.
Use SHA-256 only, bounded 4 MB archives, no compression transformation.
Verify using an authenticated catalog root, not a root supplied by an untrusted
archive. Never treat the scope label as ACL or registry candidates as verified
ownership. Store by archive SHA-256 under a private scope-specific R2 prefix;
publish a catalog only after successful readback and verification. Preserve
upstream provenance and licensing manifests. iotaDB can materialize verified
payloads with its existing ingestion tooling; no additional network service.
The CLI runs independently from the main Webfold workspace.

## MASL manifest and delta plan

The MASL scope document exposes data and archive paths, with native tag-42
links to SHA-256 CIDs. The namespaced Webfold metadata binds source catalog,
provenance, CAR root and payload byte range. The `resources` paths are logical
identifiers, never local filesystem paths or arbitrary URLs.

```sh
cargo run --manifest-path tools/webfold-cas/Cargo.toml -- masl-build CATALOG_KEY catalog.json locators.json EXPECTED_ROOT manifest.cbor
cargo run --manifest-path tools/webfold-cas/Cargo.toml -- masl-plan SCOPE CATALOG_KEY catalog.json locators.json EXPECTED_ROOT verified-inventory.json
```

The inventory is a JSON array of CAR CIDs whose corresponding local bytes have
already been verified. The planner does not delete data, grant permissions, or
perform network requests. Obtain the root via an authenticated channel and
enforce tenant/source authorization before retrieving any resource. Verify
received payload CIDs before index materialization. No arbitrary HTTP headers
are reflected, no embedded data is executed, and no public RASL route is added.
