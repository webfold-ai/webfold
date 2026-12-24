# disclosure-lookup

Where to report a security issue for each domain, from [lookup.disclose.io](https://lookup.disclose.io): give it domains, get one JSON line per input naming the owner and the verified reporting routes. It is the Rust port of the contract [disclose/bbot-lookup](https://github.com/disclose/bbot-lookup) publishes, shaped for pipelines the way [disclose/dio-lookup](https://github.com/disclose/dio-lookup) is.

This crate lives in the webfold workspace at `crates/disclosure-lookup` (Orca item 780). It is a workspace tool like `webfold-wizard`: built from source, `publish = false`.

```sh
cargo build -p disclosure-lookup --release
./target/release/disclosure-lookup github.com cloudflare.com mozilla.org
cat hosts.txt | ./target/release/disclosure-lookup | jq -r 'select(.status=="complete") | "\(.domain)\t\(.routes[0].value)"'
```

## What it sends, and where

**This tool sends every registered domain you give it to lookup.disclose.io, one request per domain.** That is how it works, and there is no offline mode. If your target list is confidential, do not use this tool on it.

- It sends the registered domain only (`example.com`, not `vpn.example.com`), one request per domain. A site on shared hosting is its own domain (`alice.github.io`, not `github.io`).
- It never sends IP addresses, internal names (`vpn.corp.internal`, `printer.local`, `router.home.arpa`), bare public suffixes (`co.uk`), or anything else that is not under a public suffix. Such inputs get a `skipped` row and nothing leaves the machine.
- Each request carries the client name and version (`disclosure-lookup/0.1.0`, also the User-Agent) and a random session id made fresh for each run. It adds nothing else about you or your machine; with `--api-key`, the key.
- The API's TLS certificate is always verified, `http:` endpoints are refused, and redirects are never followed.
- It makes no request to the target.
- The registered domain is computed offline against the Public Suffix List (ICANN and private sections) bundled with the `psl` crate; nothing is downloaded.

Finding a contact is not permission to test. Check the owner's policy first; every row carries the line `A reporting route is not permission to test.`

## Use

```
disclosure-lookup [options] [domain ...]
cat hosts.txt | disclosure-lookup [options]
```

Each argument, or each line of stdin when there are no arguments, may be a domain, a `host:port` or a full URL; scheme, userinfo, path, query, fragment, whitespace and a trailing dot are dropped and the name is lowercased. The same registered domain is asked once however many times it appears, and every input that resolved to it gets the same answer.

One JSON object per input on stdout; progress and errors on stderr.

```json
{"input":"www.github.com","domain":"github.com","status":"complete","owner":"GitHub","route_class":"authorized_agent","routes":[{"kind":"bug_bounty","route_class":"authorized_agent","value":"https://hackerone.com/github","confidence":"high","source":"security-txt","label":"Disclosure Program (via security.txt)","delivery_agent":"HackerOne","recommended":true},{"kind":"psirt","route_class":"related_party","value":"security@github.com","confidence":"high","source":"first-psirt","label":"GitHub Email","purpose":"intake","recommended":false}, …],"coordinator":"https://www.kb.cert.org/vuls/report/","note":"A reporting route is not permission to test."}
```

| field | meaning |
|---|---|
| `input` | what you gave, reduced to a host name |
| `domain` | the registered domain that was sent; `null` when nothing was sent |
| `status` | `complete`, `partial` or `failed` as lookup.disclose.io reports it; `skipped` when nothing was sent; `error` when the API could not be reached or answered oddly (`reason` or `error` says which) |
| `owner` | the organization lookup.disclose.io attributes the domain to, or `null` |
| `route_class` | the API's summary: `first_party`, `authorized_agent`, `responsible_operator` or `related_party`; `inferred` or `none` when there is no verified route |
| `routes` | every verified route that belongs to the owner, its authorized agent or a related party, the API's recommendation first (`recommended: true`), each value once, each with `kind`, `route_class`, `value`, `confidence`, `source`, `label` and, when known, `delivery_agent` and `purpose` |
| `coordinator` | a verified coordinator such as CERT/CC when the API knows one. A coordinator is not the owner's contact: it is named apart and never appears in `routes` |
| `request_id` | the API's request id, when it sent one |

An unverified lead (a `security@` by convention, an unreachable program page) is never a route. Text from the API is stripped of control characters, whitespace-collapsed and cut to a fixed length before it reaches a row.

Options: `--api-key KEY` (or `DISCLOSE_LOOKUP_API_KEY`; raises the rate limit), `--endpoint URL` (`https:` only; default `https://lookup.disclose.io/api/lookup`), `--rate-limit N` (default 25 per minute; the API allows 30 per minute per session without a key), `--max-lookups N` (default 500 per run), `--timeout SECS` (default 30). A 429 or 503 is retried once after the `Retry-After` the API asks for (at most 120 s).

Exit status: 0 when at least one input got an answer from the API; 1 when none did (nothing to look up, everything skipped, or every lookup failed); 2 on a usage error.

## Build and test

```sh
cargo test -p disclosure-lookup
cargo clippy -p disclosure-lookup --all-targets -- -D warnings
cargo fmt -p disclosure-lookup -- --check
```

No test touches the network. The request path is covered in `src/run.rs` against the synthetic responses in `tests/fixtures/` (see the README there for what they are and why), and `tests/cli.rs` runs the binary on inputs the contract says are never sent, so the privacy boundary and the exit codes are checked end to end without a request.

## Dependencies

`ureq` (rustls, webpki roots; the one HTTP client, already in the workspace graph), `serde` and `serde_json` (workspace pins), `psl` (the Public Suffix List as a static snapshot), `uuid` (the random session id from the OS). No cookies, no tokio, no CLI framework.

## Upstream and licence

The behaviour contract is the one [disclose/bbot-lookup](https://github.com/disclose/bbot-lookup) publishes in its README ("What it sends, and where") and in the responses it recorded; the API shapes come from the [lookup.disclose.io OpenAPI document](https://lookup.disclose.io/openapi.yaml). That upstream project is **AGPL-3.0-or-later** (Copyright the disclose.io Project contributors).

This crate is an independent Rust implementation of that published contract. It contains no code from the upstream Python module; it was written from the README, the recorded responses and the API document. The crate is Apache-2.0, inherited from the workspace: see [LICENSE](../../LICENSE).

The responses in `tests/fixtures/` are **synthetic**: generated for this crate to the API's shapes, with placeholder domains and invented values. They are not captured traffic and not the responses upstream recorded, so a reader does not mistake them for real answers and the provenance of the fixtures is visible without an audit. The tests prove the parser's handling of the shapes, which is the contract, not particular bytes.
