# bench/fixtures/ — fixture registry

Hand-authored fixture corpus for `webfold-view`'s parity harness. Every
fixture has a SHA-256 pin in `registry.sha256` and a sibling
`.provenance.json`. Both are produced by
`cargo run --release --bin fixture_registry`.

```
bench/fixtures/
├── registry.json              # index
├── registry.sha256            # `sha256sum -c` manifest
├── html/
│   ├── minimal.html
│   ├── minimal.html.provenance.json
│   ├── structured_article.html
│   └── structured_article.html.provenance.json
└── document/
    ├── simple.csv
    └── simple.csv.provenance.json
```

## Adding a fixture

1. Drop the file under the right domain directory
   (`html/`, `document/`, …).
2. Add a sibling `.<name>.provenance.json` describing its provenance
   (`synthetic/hand-authored`, source URL, license, etc.). This is
   what `--strict` mode requires.
3. Run `cargo run --release --bin fixture_registry` to refresh
   `registry.json` and `registry.sha256`.
4. Commit the fixture, the provenance, and the refreshed registry.
5. Run `cargo run --release --bin fixture_registry -- --check --strict`
   to verify the pin holds.

## Gate

`cargo run --release --bin fixture_registry -- --check --strict`
(`PLAN.md` M3.2's gate command). Exits non-zero on any
fixture byte-pin mismatch or missing sibling provenance.

## Negative mutation control

`fixture_registry_pin_mismatch.sh` in this directory runs the
BASELINE GREEN → MUTANT RED → RESTORE GREEN protocol by appending a
byte to `html/minimal.html` and asserting the gate flips.