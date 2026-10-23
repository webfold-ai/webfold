# Enterprise Edition scope and collection doctrine

> **Licence superseded (2026-10-23):** `webfold-ee` and `webfold-view` are Apache-2.0, and the EE boundary is no longer
> maintained. The GPL reasoning in §0 below is historical.

Status: normative, 2026-10-05. Governs `webfold-ee`, the crate that carries webfold's OSINT face
and its enterprise-only capabilities. The doctrine here is **code**, not prose: every rule in §3 has
a type, an error, and a test. Where this document and `src/policy.rs` disagree, the code is wrong.

## 0. Licensing and distribution (owner decision 2026-10-05)

**The core is open source: GPL-3.0-or-later, matching `apeiron`, including the apeiron GPL
exception.** That covers `webfold` and this crate (the OSINT face included — it is core capability,
and GPL is what makes it safe to publish).

**The SaaS platform is a separate, closed image.** Owner decision: we ship our own container image
for the SaaS platform, carrying the enterprise-gated features. This is the standard open-core shape
and it is compatible with GPL, because the closed platform never *links* the core into a closed
binary — it runs the GPL image as its own process/containers and talks to it over its API (HTTP,
CLI, or the substrate's term protocol). GPL's copyleft reaches derivative works, not arm's-length
use of a separate program. Concretely:

| Artifact | Licence | Contains | Ships to |
|---|---|---|---|
| `webfold` core | GPL-3.0-or-later + apeiron exception | fetch, lift, fold, WARC, sinks | everyone |
| `webfold-ee` (this crate) | GPL-3.0-or-later + apeiron exception | OSINT face, tor, scan-raw, sandbox, headless | everyone (core capability, gated by feature) |
| **SaaS platform image** | closed, proprietary | control plane, tenancy, billing, policy, the enterprise feature set, orchestration | our SaaS customers only |
| SaaS build of the core | GPL (unmodified aggregate) | the core images the platform runs | to SaaS customers as containers |

What this means for the design, and it is the opposite of a restriction:

1. **The split is distribution, not exclusion.** Nobody is trying to stop a competitor reading the
   core. We compete on the image, the SLA, the operated platform and the gated features.
2. **The boundary is a process boundary.** Anything proprietary in the SaaS image must talk to the
   core over an API. The moment we `use` GPL crates from a closed binary, we owe the source. So the
   core's **API/ABI is the product surface** we keep stable, and it is deliberately narrow.
3. **Features are gated in two independent places, on purpose.** Cargo features (§2) are the
   *build-time* gate: an OSS build cannot compile a privileged capability even by accident. The
   *image* is the *entitlement* gate: an entitled customer gets an image whose feature set and
   policy are configured for them. Neither alone is sufficient, and a customer cannot reach an
   enterprise capability by rebuilding — only the image grants it.
4. **What the SaaS layer may add is orchestration, tenancy, billing and policy** — the things that
   are per-customer state. What it may not do is fork core logic into a closed binary; that is the
   line the licence actually draws, and it is cheap to respect.

The previous draft of this section claimed the split prevented competitors from inheriting the
capability. Under GPL that claim is false and it has been removed.

## 1. Why this crate exists (two reasons, now that licensing is settled)

1. **Capability containment.** Tor transport (`arti-client` + the whole `tor_proto` graph), raw-socket
   scanning (`CAP_NET_RAW`), the Landlock sandbox and headless CDP are privileged by nature. In the
   main crate they are `features` of a binary that "builds everything anyway". Out here they are a
   separate artifact a customer can decline to install, and a build that never pulls `arti-client`
   cannot leak it.
2. **Doctrine belongs next to the capability.** The OSINT face collects from the open web about
   people. The rules that constrain it (§3) must ship in the same crate as the code they constrain,
   not in a wiki a user never reads.

## 2. Feature matrix

| Feature | Default | Pulls | Meaning |
|---|---|---|---|
| `osint` | **off** | — | the OSINT face: `ip`, `phone`, `username`, `sites`, `calibrate` |
| `tor` | off | `arti-client`, `http`, `tor-rtcompat` | onion collection (moved from webfold) |
| `ee` | **on** | — | the enterprise surface as a whole; the single switch a customer buys |

`osint` implies `ee`. No default features ship a capability that touches a third party's data or a
privileged syscall. webfold's own `Cargo.toml` gains `webfold-ee = { path = ..., optional = true }`
behind an `ee` feature so the OSS build never compiles this code at all.

Features are the *build-time* gate. The SaaS image is the *entitlement* gate (§0.3). An entitled
customer receives an image with a configured feature set and policy; a rebuild from the public source
gets the default (nothing privileged) regardless of what they paid someone else for.

## 3. Collection doctrine — the conservative product scope

**In scope, with provenance (v1):**

- **public company** research: registered entities, filings, officers, ownership as published.
- **domain and infrastructure** research: DNS, TLS, WHOIS-published data, hosting, certificate
  transparency — all facts the operator published for anyone.
- **threat-report** research: published advisories, CVEs, IOC feeds, incident write-ups.

**Out of scope, refused by `policy.rs` with a typed error, not a log line:**

- **bulk personal dossiers** — assembling a profile of a natural person from many sources.
- **breach-data enrichment** — joining credential/breach corpora onto an identity.
- **covert profile aggregation** — correlating across accounts or identities to build a picture the
  person did not publish about themselves and could not see or correct.

The governing principle, stated once: **publicly available personal information is not free to
collect and use however we like.** Australia's OAIC guidance (May 2026) is explicit that lawful,
fair and proportionate collection applies to public data and that automated scraping of personal
information warrants particular caution. So the default is conservative, and the conservative scope
is the *product*: public company, domain and threat-report research **with provenance**, not
people-tracking.

The design consequence that makes this real rather than aspirational:

- Every emitted statement carries provenance (`ArchiveRef`: WARC path, capture record id, byte
  offset, payload length, hex digest) — from the citation-graph spec. A probe that cannot archive
  its response emits nothing (`FailClosed`).
- **Personal-data classes are refused structurally**, by probe class and by join, not by a prompt.
  A `username` probe returns *site-level reachability for a client-supplied asset handle*, never a
  dossier; anything that would require joining across identities is refused at the API boundary
  (`ScopeRefused { class }`).
- Proportionality is a property of the request: `ScopePolicy::admit(Probe)` takes the operator's
  declared purpose and subject type, and the default for an undeclared purpose is `refuse`.

## 4. What moves out of `webfold`

**Moved out of `webfold`** (verified moved, not copied):

| Was in `webfold` | Now |
|---|---|
| `src/osint/*` (GhostTrack port: ip, phone, username, sites, calibrate) | `webfold-ee/src/osint/` |
| `src/cli/osint.rs` (the CLI face) | `webfold-ee/src/cli_osint.rs` + the `webfold-ee` binary |
| `tests/osint_faces.rs` (38 tests) | `webfold-ee/tests/osint_faces.rs` |
| `src/fetch_tor.rs` + the `tor` feature and its three deps | `webfold-ee/src/transport/tor.rs` |
| the six `osint_*` MCP tools + dispatch in `src/mcp.rs` | `webfold-ee/src/mcp_osint.rs` |
| the six `webfold_osint_*` MCP tools in `src/bin/webfold_mcp.rs` | `webfold-ee/src/mcp_osint.rs` (one surface, not two) |

**Staying in `webfold`, deliberately** — these are core capabilities, and gating them would only
make the open build worse for no gain:

| Stays | Why |
|---|---|
| `scan`, `scan-raw`, `syscall` | a network planner and the raw-socket path: no personal data, no privileged *policy*, and it is a signature OSS capability. Moving the scanner into EE would gate the thing people actually come for. |
| `sandbox` (Landlock) | it makes untrusted content SAFE. Gating a safety feature behind an edition is the wrong direction. |
| `headless` / `cdp` | ordinary browser acquisition, needed by everything from rendering to acquisition. |
| `lift`, `fetch`, `warc`, `sink`, `media`, `pii` | the core itself. |

The gate exists where the risk is: **collection of third-party data** (the OSINT face) and the
heavy **anonymity transport** (tor). Everything that makes the tool better stays free.

**The move is done, and one design point came out of it.** `webfold` does NOT re-export the OSINT
face behind a feature: a re-export needs a `webfold -> webfold-ee` dependency edge, and (a) that is
a cycle cargo cannot resolve and (b) it would drag GPL copyleft back into the core through us. The
dependency runs one way — `webfold-ee -> webfold` — so the face is simply gone from the core and the
EE binary owns it. Measured after the move: `webfold` compiles clean (`cargo check --lib --bin
webfold --bin webfold-mcp`), and `webfold-ee` carries 52 green tests (38 moved OSINT faces + 14
policy/MCP). One incidental benefit: the MCP surface can now apply the doctrine, because the doctrine
lives in the same crate as the tool.

## 5. DoD for every change in this crate

- `cargo test --workspace` green; clippy `-D warnings` counts compared against **this crate's own
  baseline**, recorded on first run (no baseline is claimed here because none has been measured).
- Every scope rule has a test that **goes red when the rule is removed** (mutation control): drop
  the `ScopeRefused` branch and the dossier test must fail, not pass silently.
- No capability is reachable without an explicit feature.
- Every network path archives or fails closed.
- Provenance fields are never optional.