# INTERNET-SCAN-LANE.md — Internet-scale scan / grab / enrichment peers

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

Scope: the OSS engine layer under attack-surface-management and CTI products
(the self-hosted equivalent of a Shodan/Censys data pipeline) — L4 sweep, L7
banner/handshake grabbing, mass DNS, service fingerprint databases, TLS
fingerprinting, GeoIP/ASN annotation, Certificate Transparency ingest, and the
store+search platforms over the results. This document records that peer family
as **product-surface heuristics** and maps it to the Webfold stack, in the same
shape as [`CTI-LANE.md`](CTI-LANE.md) and [`LANES-EXTENSION.md`](LANES-EXTENSION.md).
It is about building the collection/enrichment infrastructure, not about
consuming Shodan or Censys as a data feed.

**This is a design + classification document. No scan lane was run and no host
was scanned.** The only executions behind it are a `webfold-scanner` pass (§1)
over shallow clones of 19 OSS engines using
[`packs/internet-scan.yaml`](packs/internet-scan.yaml), plus reading their
READMEs and licences. The one packet-generating tool this repo already builds on
(`transport`) is used against `webfold`'s own fixtures, never against the
public internet.

Evidence labels: **MEASURED**, **CONFORMANCE**, **DIRECTIONAL**, **UNMEASURED**,
**BLOCKED**, per `bench/competitive/TECHNOLOGIES.md`.

## 0. Authorization gate (precondition for any live lane)

Every lane below runs against **local fixtures and a local target range we
own**, never the public internet. Operating any of this against real address
space is out of scope for `webfold` and gated, elsewhere, on: written
authorization for the source and target ranges; the scanning-conduct norms the
ZMap project documents (identify the scanner by reverse DNS + a hosted notice
and WHOIS abuse contact, honour an opt-out blocklist applied at the address
generator, rate-limit and randomise per destination network); and banner/cert
observation only — no credential attempts, no exploit payloads, no
vulnerability triggering. A lane that would need a live internet scan to
produce its number is marked **BLOCKED (needs authorized range)** and stays
that way here.

## 1. Peer surface — what the OSS engines are (MEASURED, heuristic)

`webfold-scanner scan <repo> --packs bench/peer-lanes/packs` with `internet-scan@v1`,
run 2026-09-30 against shallow clones. Binary built from webfold main `8b164d6`
with its superdocuments/transcode pins moved to GitHub locally so it builds
here. Every row hand-checked against the evidence file; raw summary in
[`results/internet-scan-2026-09-30.txt`](results/internet-scan-2026-09-30.txt).

| Repo | Head | Classes (internet-scan@v1) | Conf. | Rows | Layer / hand check |
|---|---|---|---|---:|---|
| zmap/zmap | `9c28f45` 2026-08-27 | PORT_SCANNER | med | 7 | Stateless L4 sweep. Apache-2.0. README: full IPv4 SYN sweep in minutes on 10GbE. Correct. |
| robertdavidgraham/masscan | `94e118c` 2026-04-23 | PORT_SCANNER | med | 1 | Stateless L4. **AGPL-3.0** (copyleft — matters for embedding). Correct. |
| projectdiscovery/naabu | `88bbcd0` 2026-09-28 | PORT_SCANNER + L7 + DNS | high | 10 | L4 port scan w/ optional host discovery. MIT. |
| zmap/zgrab2 | `a123179` 2026-09-19 | L7_GRABBER + TLS_FINGERPRINT + DNS | high | 15 | The application-layer grabber for ZMap: ~30 protocol modules (`modules/`: ssh, tls, http, mysql, mssql, redis, mongodb, modbus, bacnet, jarm…). Apache-2.0 + ISC fork. Correct; DNS row is `miekg/dns` indirect. |
| stanford-esrg/lzr | `fe26000` 2026-01-06 | L7_GRABBER | high | 2 | Fast service identification on unexpected ports; pairs with ZMap; ~18 protocols. Apache-2.0. Correct. |
| projectdiscovery/httpx | `d3b9d3d` 2026-09-11 | L7 + TLS_FINGERPRINT + DNS + CT_LOG | high | 11 | HTTP prober/toolkit. MIT. CT_LOG row is a `tlsx` transitive dep, not a CT client here — over-tag (gap 1). |
| projectdiscovery/tlsx | `ffe1cfe` 2026-09-07 | TLS_FINGERPRINT + L7 + DNS + CT_LOG | high | 11 | TLS grabber/fingerprinter. MIT. |
| zmap/zdns | `ed0c479` 2026-09-28 | DNS_ENUM + L7 | high | 17 | Fast CLI DNS (`miekg/dns`). Apache-2.0. Correct. |
| projectdiscovery/dnsx | `7228e47` 2026-09-29 | DNS_ENUM + L7 | high | 5 | Fast DNS toolkit (`retryabledns`). MIT. Correct. |
| nmap/nmap | `11fd5e7` 2026-09-28 | FINGERPRINT_DB | high | 2 | `nmap-service-probes` (11,969 `match` lines) + `nmap-os-db`. **NPSL** (not OSI-free; a service that bundles it needs care). The service-probe DB is the asset, usable as a fingerprint reference. |
| rapid7/recog | `2d19677` 2026-09-29 | FINGERPRINT_DB | high | 51 | 52 XML fingerprint DBs (banners, certs, favicons…). BSD-2-Clause. Cleanest reusable fingerprint corpus here. |
| projectdiscovery/nuclei | `54f9310` 2026-09-29 | FINGERPRINT_DB + L7 + TLS + DNS + CT | high | 12 | Template-driven detection engine. MIT. FINGERPRINT_DB correct; several classes are transitive deps (gap 1). |
| salesforce/jarm | `e00ad79` 2026-08-13 | TLS_FINGERPRINT | med | 1 | Active server-side TLS fingerprint. BSD-3-Clause. Correct. |
| FoxIO-LLC/ja4 | `16b96d9` 2026-09-22 | TLS_FINGERPRINT | med | 6 | JA4+ suite. **Split licence: JA4 (client) is BSD-3-Clause; JA4S/JA4H/JA4X/JA4T/JA4SSH etc. are FoxIO License 1.1 — patent-pending, and a "Competing Use" clause forbids offering substantially similar functionality in a commercial product.** This is the one hard licence flag in the set. |
| d-Rickyy-b/certstream-server-go | `6ae7d17` 2026-09-14 | CT_LOG | high | 4 | CT log → websocket stream (`ct.googleapis.com/logs`). MIT. Correct. |
| owasp-amass/amass | `79299dc` 2026-04-06 | CT_LOG + DNS_ENUM | high | 2 | Asset discovery incl. CT + DNS. Apache-2.0. |
| maxmind/GeoIP2-python | `21dfc89` 2026-09-28 | GEOIP_ASN | high | 2 | MaxMind reader (`geoip2`, `maxminddb`). Apache-2.0 code; **the GeoLite2/GeoIP2 databases are separately licensed (MaxMind EULA, attribution + redistribution limits) — the DB, not the reader, is the constraint.** |
| ivre/ivre | `92f0c5d` 2026-09-10 | SCAN_PLATFORM + PORT_SCANNER + TLS_FINGERPRINT | high | 63 | The self-hosted "build-your-own-Shodan" platform: ingests nmap/masscan/zgrab/zdns, stores + indexes, web UI. **GPL-3.0.** The closest whole-product peer. |
| smicallef/spiderfoot | `0f815a2` **2023-11-05** | CT_LOG + FINGERPRINT_DB | high | 2 | OSINT automation. MIT. Last commit 2023 — stale. |

What this establishes:

- The category decomposes into **five separable engines** — address generation +
  L4 sweep (zmap/masscan), L7 grab (zgrab2/lzr), mass DNS (zdns/dnsx),
  fingerprint DB (nmap-probes/recog), and enrichment (GeoIP/ASN, CT, TLS
  fingerprint) — plus **one platform** (IVRE) that only *orchestrates and
  stores* the others. Nobody ships one monolith; the value is the seam between
  stages and the result index.
- **Licence spread is the real constraint, not capability.** masscan and IVRE
  are copyleft (AGPL/GPL); nmap's probe DB is NPSL; JA4+ (the server/derived
  fingerprints) is source-available with a competing-use bar; the MaxMind
  GeoLite2 DBs carry their own EULA. A clean-room commercial build leans on the
  Apache/BSD/MIT engines (zmap, zgrab2, zdns, recog, jarm, JA4-client,
  certstream) and treats the copyleft/gated ones as reference only.
- None of these engines convert or normalize document/HTML payloads, diff
  results over time, or redact — the same gap the CTI collectors have. That is
  where webfold + superdocuments + iotadb attach.

Scanner gaps found this pass (recorded for `bench/webfold/src/scanner`, not fixed):
1. Transitive Go deps produce class rows (httpx/nuclei tagged CT_LOG via a
   `tlsx`→CT dep they don't call directly). `go.mod` `// indirect` lines should
   be down-weighted vs. direct requires.
2. Same substring-match hazard as `cti.yaml` (CTI-LANE §1 gap 3); the pack
   anchors short names (`geoip2==`, `"geoip2"`).

Reproduce: `git clone --depth 1 --filter=blob:limit=2m https://github.com/<repo>`
then `webfold-scanner scan <dir> --packs bench/peer-lanes/packs --out <out> --meta <owner/repo>`.
(`webfold-scanner fetch` returns 403 through this host's proxy; use `git clone`.)

## 2. Surface → Webfold component map

| Stage | OSS reference | Webfold component | State |
|---|---|---|---|
| Address generation + opt-out blocklist | zmap cyclic permutation | none | **gap** — build on `transport`; blocklist is a policy object like CTI's source policy |
| Stateless L4 sweep | zmap, masscan | `transport` (raw TCP/UDP, native stack); no stateless SYN engine yet | **gap** |
| L7 handshake / banner grab | zgrab2, lzr | webfold `fetch.rs`/`headless.rs` (HTTP); `transport` TLS; superdocuments for any doc payload | partial — HTTP shipped, non-HTTP protocol modules absent |
| Mass DNS | zdns, dnsx | webfold `dns.rs` (hand-rolled A/AAAA/MX/TXT/NS, raw UDP wire codec) | shipped for correctness; not tuned for mass-resolve rates |
| Service fingerprint DB | nmap-service-probes, recog | webfold `tech_stack.rs` + `scanner/` YAML packs (this doc's packs are examples) | shipped shape; small corpus vs. recog's 52 DBs |
| TLS fingerprint | jarm, JA4+ | `transport` TLS + webfold `ssl_chain.rs` (DER/ASN.1 cert reader); no JARM/JA4 emitter | **gap** (JA4-client is BSD; JA4+ server is gated) |
| Cert / chain inspection | zcrypto | webfold `ssl_chain.rs` | shipped |
| Certificate Transparency | certstream, ct-go | none | **gap** — a `Source` impl over CT logs feeds CTI-LANE too |
| GeoIP / ASN annotation | maxminddb, geoip2 | none | **gap** — reader is trivial; the DB is the licensed asset |
| Result store + search + UI | IVRE | iotadb (log-search peer vs Quickwit, iotadb-bench C1); memoryfold | shipped separately, not wired |
| Version identity / dedup of observations | (ad hoc) | hashtrinity content addressing | shipped |
| Redaction before persist/share | none | webfold `pii.rs` + `Record::redact()` | shipped; CTI-6 gate applies |
| Estate correlation / posture | none in this set | netfold estate + evidence envelopes | shipped, adjacent |
| Robustness vs hostile responders | none | faultbox; webfold stress suite | shipped |

Open gaps to build, stated plainly: a stateless SYN address-generator+sweep on
`transport`; non-HTTP L7 grab modules; a JARM/JA4-client emitter; a CT-log
`Source`; a GeoIP/ASN annotator (reader-only; ship no DB). Everything downstream
of the grab — normalize, store, dedup, redact, search — the stack already has.

How these gaps get built is decided in
[`SCANNER-CLEANROOM-PLAN.md`](SCANNER-CLEANROOM-PLAN.md): not by forking, but by
modelling each incumbent's logic as an Aeneas-translatable `#![no_std]` kernel,
proving the invariants (complete coverage, no repeat, blocklist absorbed, rate
bounded) in Lean 4, then re-implementing from the apeiron + hashtrinity basis.
So an incumbent's copyleft licence governs its source, not ours, and the fork
question is moot.

## 3. Lanes (all UNMEASURED)

Fixtures and a locally-owned target range only; see §0.

### IS-1 — L7 grab parity vs zgrab2 (local responders)
- **Fixture:** a compose of stock service containers on a private bridge
  (nginx/TLS, OpenSSH, redis, postgres, mysql, mongodb) — no public target.
- **Oracle:** zgrab2's JSON banner/cert per service on the same containers.
- **Webfold path:** `transport` connect + webfold grab for HTTP/TLS;
  gaps recorded for non-HTTP protocols with no module yet.
- **Columns:** field agreement per protocol; handshake wall-time; RSS.
- **Negative control:** a closed port must yield an empty grab in both, not a
  fabricated banner.

### IS-2 — Mass-DNS correctness vs zdns/dnsx
- **Fixture:** a frozen zone served by a local authoritative resolver
  (A/AAAA/MX/TXT/NS/CNAME, including NXDOMAIN and CNAME chains).
- **Oracle:** zdns output on the same zone.
- **Webfold path:** webfold `dns.rs`.
- **Columns:** record-set agreement; queries/sec against the local resolver
  (not the internet); truncation/TCP-fallback correctness.
- **Negative control:** a deliberately malformed response must be rejected by
  both, not parsed into a record.

### IS-3 — Fingerprint-DB coverage vs recog / nmap-service-probes
- **Fixture:** the banner/cert corpus recog ships as test data (BSD, local).
- **Oracle:** recog's own matcher over its own corpus.
- **Webfold path:** webfold `scanner/` pack matcher + `tech_stack.rs`.
- **Columns:** match precision/recall; unmatched banners; false matches.
- **Negative control:** a random-bytes banner must match nothing.

### IS-4 — TLS fingerprint vs jarm / JA4-client
- **Fixture:** local TLS responders with varied config, plus the pcap fixtures
  the JA4 repo ships.
- **Oracle:** jarm-go (BSD) and JA4 **client** (BSD-3-Clause) only. **JA4+
  server/derived fingerprints are excluded from this lane on licence grounds
  (FoxIO 1.1 competing-use); they are referenced, not reimplemented.**
- **Webfold path:** `transport` TLS + `ssl_chain.rs`; a JARM/JA4-client emitter
  is the build item.
- **Negative control:** two captures of one responder must produce a stable
  JARM; a scorer that reports drift there is broken.

### IS-5 — GeoIP/ASN annotation
- **Fixture:** the MaxMind **GeoLite2 test databases** shipped in
  `maxmind/MaxMind-DB` (test fixtures, redistributable), plus a fixed IP list.
- **Oracle:** the `geoip2` Python reader on the same DB.
- **Webfold path:** a reader over the mmdb format. **Ship no GeoIP DB in this
  repo; point at the operator-supplied licensed DB at runtime.**
- **Columns:** field agreement (country/city/ASN/org); lookup throughput.
- **Negative control:** a private/bogon IP must return no geo, not a guess.

### IS-6 — Redaction gate on scan output (mandatory, shared with CTI-6)
- Scan banners and certs can carry emails, internal hostnames, and keys.
  Persisted scan output goes through `Record::redact()` and is byte-checked for
  seeded fake secrets. **No other IS lane is reported as passing while this
  fails.**

### IS-7 — Result store + search vs IVRE
- **Fixture:** a frozen set of scan-result JSON (from IS-1/IS-2 on the local
  range).
- **Oracle:** IVRE ingest + query counts on the same JSON.
- **Webfold path:** iotadb ingest + search (ties to iotadb-bench C1).
- **Columns:** ingest completeness; query-result agreement; index size; latency.

## 4. Out of scope for this harness
- Any scan of address space we do not own or are not authorized to scan.
- Bundling or redistributing GeoIP DBs, the nmap probe DB, or JA4+ server
  fingerprints — licence-gated; referenced only.
- Credential attempts, exploit payloads, or vulnerability triggering. Banner,
  certificate and fingerprint observation only.
- Using any collected data as pretraining material (CTI-LANE §5).
