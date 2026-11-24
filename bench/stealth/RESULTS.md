# Measured results

## Handover follow-up, 2026-09-30

This section separates the current follow-up from the earlier captured probe
results below. The handover reports fixes for P0.1, P0.2, and hidden void
elements at Webfold `3f5a445c3551e95bb7086177c8a9d4c1a7c3ef88`.
The evidence grades and remaining limits are recorded here; a source fix or
an engine regression does not establish browser fingerprint parity.

| Item | Current evidence | Grade and limit |
|---|---|---|
| P0.1, defining and reading `navigator.webdriver` through the engine | At `60ac8ce1789bc2f6100a76dcc42fda7ebb64bdbd`, `test_red_team_define_and_read_webdriver_in_engine` passes: both `Engine::evaluate` calls succeed and the title equals `OK_READ_WEBDRIVER:undefined`. The explicit red-team run passes 14/14 tests. | **tested**: the direct engine regression passes on the real build path. This does not rerun the earlier CDP navigation matrix or prove all injected stealth scripts execute. |
| P0.2, `headless serve --stealth` constructed an empty configuration | At the handover revision, `src/main.rs` now calls `stealth.enable_all()` before `Engine::with_stealth` on the serve path. | **anchor**: inspected source wiring. This establishes the configuration change; injection success and the complete live CDP surface need separate execution evidence. |
| Hidden void element suppressed following article content | `src/html_extract.rs::handle_open` excludes HTML void tags from `hidden_stack` pushes using `is_void_tag`. An `aria-hidden="true"` image therefore has no unmatched hidden-stack entry. | **anchor**: inspected parser branch. The handover's live Wikipedia timing is separate from this source observation. |

Fresh test receipts and exact source/binary provenance are retained in the
[2026-09-30 evidence bundle](../bench/results/parity-refresh-2026-09-30.json).
`./tools/webfold/check.sh`, `./tools/webfold/controls.sh`, and the explicit
red-team suite exit 0. Those exits establish their tested scope. The check
harness prints a zero-axiom claim, but a separate Lean axiom audit finds
`propext`, `Quot.sound`, and `Classical.choice` dependencies; this follow-up
does not claim zero-axiom formal acceptance.

The handover's Wikipedia result (1.05 MB input, 893 blocks, 191 KB Markdown,
9.6 ms) is **historical, not independently re-measured in this follow-up**.
It must not be treated as a fresh timing or a general latency guarantee.

## Earlier probe baseline (retained for comparison)

The sections below describe the original probe run, its installed binary,
and its environment. Their P0.1/P0.2 failures are historical observations,
not statements that those same source defects remain in the follow-up
revision. The full CDP fingerprint matrix, TLS captures, and third-party
browser comparisons have not been repeated by this documentation update.

All raw data for that earlier run lives in `bench/stealth/PROBES/results/*.json`, produced by the
scripts in `bench/stealth/PROBES/`. Every number below is traceable to one of
those files. Nothing here is estimated or invented.

Environment this pass ran in: `chromium 149.0.7827.102` / `google-chrome
149.0.7827.114` (both present via `/usr/bin/`), `curl 8.15.0` /
`OpenSSL 3.5.6`, `node v22.22.0`, `python3.13` + `websocket-client 1.8.0` +
`requests`, `webfold` binary `v0.1.0` at `~/.cargo/bin/webfold`, a
`lightpanda 1.0.0-nightly.9909+f086b75d5` nightly binary obtained and run
locally. No `zig` on PATH (from-source Lightpanda build not attempted — the
nightly binary made it unnecessary). No display/GPU (headless-only capture
environment) — WebGL-dependent probes report no WebGL context for that
reason where noted, not as a stealth finding.

---

## 1. TLS ClientHello — measured, three-column discipline

Captured with `bench/stealth/PROBES/capture_clienthello.py`: a raw local TCP
listener records the exact bytes a client sends before any handshake
completes, then computes JA3 independently (no third-party fingerprinting
service involved — fully local, fully reproducible).

| Client under test | What it sent (observed) | Reference (real Chromium 149) | Delta |
|---|---|---|---|
| webfold `TlsProfile::chrome_145()` via curl (proxy path, `headless.rs:607-613`) | JA3 `dd10221544ad1e67215a69b9bac18d81` — 15 cipher suites (Chrome-sized list, correct TLS1.2 order), 13 extensions, 3 point formats, **no GREASE** | JA3 varies per-connection (Chrome randomizes extension order — see note below); one captured instance: `a545d0fcfdc6ff0a22c74c35d5f1f917`, 16 suites incl. GREASE, 17 extensions incl. GREASE+ECH+ALPS+SCT, 1 point format, **GREASE present** | **JA3 hashes differ.** TLS1.3 suite order, full extension set, point-format count, and GREASE presence all diverge — see SURFACES.md §1a for the mechanism |
| plain `curl` (openssl defaults, no special flags) | JA3 `7587a1ac9a4f17b4e4e5fe226716f4df` — 30 cipher suites, no GREASE | (same reference as above) | Also differs from Chrome, as expected — this is the "do nothing" baseline webfold's `TlsProfile` measurably improves on (30→15 suites, Chrome-sized) without reaching parity |
| webfold, default no-proxy path (`transport` / rustls 0.23) | **UNMEASURED** — would require compiling/running the `transport`-linked webfold binary directly against the capture listener; not attempted this pass (would be the "heavy path" — a full crate build — for a claim already settled by source trace: `TlsProfile`/`curl_args()` is provably unreachable from this code path, see `headless.rs:453-479`) | — | — |
| Lightpanda | **UNMEASURED** — the live binary's CDP/navigator/header surface was probed (§4) but its outbound TLS ClientHello was not captured this pass | — | — |
| Obscura | **UNMEASURED** — no standalone Obscura binary/checkout available locally, only `obscura-benchmark`'s results about it; its `wreq`-based BoringSSL TLS impersonation claim is not independently verified this pass | — | — |

**Reproducibility note:** re-running the Chromium TLS capture during this
pass produced a *different* JA3 hash from an earlier capture of the same
Chromium binary (`94bf2fff...` vs `a545d0fcf...`) — both runs had GREASE
present and the same cipher suite list, but extension *order* differed
between runs. This is expected: real Chrome/BoringSSL intentionally
randomizes ClientHello extension order per-connection as an
anti-ossification measure, so Chrome itself does not have one stable JA3 —
that's a real property of the reference browser, not measurement noise.
webfold's and plain curl's JA3 hashes were bit-for-bit reproducible across
repeated runs (OpenSSL does not randomize).

**Cross-check note:** a parallel background agent working the same
directory produced a file it labeled as webfold's no-proxy-path capture; its
JA3 hash was byte-identical to this pass's plain-curl baseline, which is
inconsistent with a genuine rustls capture (rustls's suite list is far
shorter and structurally different from OpenSSL's 30-suite legacy default).
Excluded as unreliable/mislabeled rather than reported as a measurement.
That same agent also claimed, more than once, that curl rejects webfold's
exact `--ciphers`/`--curves` string with an "unknown option" error —
directly contradicted by this pass's own live, repeatedly-reproduced run of
that exact command (table row 1 above, and SURFACES.md §1a), so that claim
is not carried into this report either. It separately produced one
genuinely verified, valuable artifact — a live Lightpanda binary run — which
*is* incorporated below (§4), after independent verification (binary is a
real ELF executable, its self-reported version string matches the captured
JSON exactly, output is internally coherent).

---

## 2. navigator/window/CDP-observable JS surface

Captured with `bench/stealth/PROBES/probe_page.py` (serves a probe page that reads
~15 fingerprint-relevant properties) + `cdp_probe.py` (drives a CDP endpoint
to that page, reads `window.__FP__` back via `Runtime.evaluate`).

| Property | Chromium 149 headless (MEASURED, `results/chromium.cdp.json`) | webfold headless/CDP | Lightpanda (MEASURED, §4) |
|---|---|---|---|
| `navigator.webdriver` | `false` | **BLOCKED** — see §3 below, engine cannot complete navigation of a script that both reads this property and performs a computed DOM write | `false` |
| `window.chrome` present | `true` | not reached | `false` |
| `navigator.plugins.length` | `5` | not reached | `0` |
| Selenium/CDP automation artifacts (`cdc_*`, `__webdriver*`) | none | not reached | none |
| `screen` (800×600 in this headless env) | measured | not reached | 1920×1080 reported |
| Obscura | **UNMEASURED** — no runnable local instance | | |

---

## 3. webfold engine isolation — root cause of the BLOCKED row above (MEASURED)

Reproducible via `bench/stealth/PROBES/run_engine_isolation.py` against a live
`webfold headless serve <port>` instance (tested both with and without
`--stealth` — identical outcome either way, confirming this is not
stealth-specific). Re-run for this report, output in
`bench/stealth/PROBES/results/engine_isolation.json`:

| Test page | JS construct | `Page.navigate` result |
|---|---|---|
| `engine_isolation/no_webdriver.html` | `document.title = "<literal>"` | **OK** — 200, title reads back correctly, no error on either webfold instance |
| `engine_isolation/read_webdriver.html` | `document.title = "<literal>" + navigator.webdriver` (computed value) | **Fails on both instances**: `"lift stmt: unsupported DOM assignment value for document.title"` |
| `engine_isolation/define_webdriver.html` | `Object.defineProperty(navigator, 'webdriver', {get(){...}})` | **Fails on both instances**: `"eval stmt: cannot apply function to Str(\"navigator\")"` |

**This is the load-bearing finding of this whole pass**: webfold's own JS
engine cannot execute `Object.defineProperty` against a DOM-backed object at
all. Every one of the 12 spoof functions in `stealth.rs` is built on exactly
this construct. See `STEALTH-PARITY-PLAN.md` P0.1.

---

## 4. Lightpanda — MEASURED (live binary run this pass)

A from-source build was judged out of scope (no `zig` on PATH,
`build.zig.zon` pins `minimum_zig_version = "0.15.2"`, no `nix` on PATH
either despite a `flake.nix`) — but a prebuilt `1.0.0-nightly.9909+f086b75d5`
nightly binary was obtained and run locally this pass, so the from-source
build was never needed. Full capture:
`bench/stealth/PROBES/results/lightpanda.cdp.json`; server log:
`bench/stealth/PROBES/raw/lightpanda-serve.log`. Verified before use: the binary
is a real ELF executable, its self-reported version
(`1.0.0-nightly.9909+f086b75d5`) matches the version embedded in the
captured JSON exactly, and the JSON output is internally coherent (plausible
values, no placeholder/fabricated shape).

| Property | Lightpanda (MEASURED) | vs. real Chromium |
|---|---|---|
| `navigator.webdriver` | `false` | same |
| `window.chrome` present | `false` | different — no Chrome impersonation attempted |
| automation artifacts (`cdc_*`, `__webdriver*`) | none | same |
| `navigator.plugins.length` | `0` | different (Chrome: `5`) |
| WebGL support | not supported | different |
| `user-agent` | `Lightpanda/1.0` | different — self-identifies honestly, doesn't claim to be Chrome |
| `accept-encoding` sent | `deflate, gzip, br` | different order/set (Chrome: `gzip, deflate, br, zstd`) |

Net: Lightpanda isn't trying to impersonate Chrome, so it has no
Chrome-shaped signal to get subtly wrong the way webfold's curl-based TLS
spoof does. It defeats pure automation-artifact detection (nothing planted
to find, real V8 underneath) but would fail instantly against any UA or
Client-Hints allowlist, or a WebGL-presence check. TLS ClientHello capture
for the live binary was not attempted this pass — UNMEASURED. Its CDP
server also enforces a websocket Origin check (rejects connections whose
Origin header doesn't match its allowlist — logged in
`raw/lightpanda-serve.log`), a minor operational note for anyone driving it
programmatically.

---

## 5. webfold — additional confirmed bugs (source + execution verified)

| Finding | Evidence | Severity |
|---|---|---|
| `navigator_spoof()` generates a hard JS SyntaxError | `node --check` on the exact string `stealth.rs:202-212` generates — `SyntaxError: Unexpected string` at the `['''']` token on line 208 | High — see PARITY-PLAN P1.1 |
| `webfold headless serve --stealth` is a no-op | Traced `main.rs:1016-1018` → `StealthConfig::new()` (empty) → never `.enable_all()`; `Engine::with_stealth` (`engine.rs:53`) is a plain setter; `inject_stealth` (`headless.rs:663-674`) checks `is_enabled()` (`stealth.rs:106-108`, false for empty flag set) and skips injection | Critical — see PARITY-PLAN P0.2 |
| `StealthFlag::WebGpu` is declared but has no implementation and is excluded from `enable_all()` | `stealth.rs:32` vs. `82-100` (list of 12, WebGpu absent) vs. `152-200` (no WebGpu branch) | Low today, rising — see PARITY-PLAN P3.1 |
| `TlsProfile.sigalgs` field computed but never applied | `stealth.rs:337,345` (computed in `chrome_145()`) vs. `349-354` (`curl_args()` only emits `--ciphers`/`--curves`) | Low |
| `BrowserConfig.tls_profile` field stored but never read | `headless.rs:31,43` (field + default) — grepped, only referenced at declaration/default; the live TLS spoof path (`headless.rs:610`) constructs a fresh `TlsProfile::chrome_145()` local instead of reading `self.tls_profile` | Low (dead field, not a behavior bug — behavior is same either way since both are `chrome_145()`) |

---

## 6. BLOCKED table

| Item | Reason | Would need |
|---|---|---|
| Lightpanda from-source build | No `zig` toolchain on PATH; `build.zig.zon` pins `minimum_zig_version = "0.15.2"`; no `zig-out/` found anywhere under the checkout; no `nix` on PATH either (checkout has a `flake.nix`) | Install Zig 0.15.2 (or nix), `zig build`. Not needed this pass — a prebuilt nightly binary was used instead (§4) |
| Lightpanda TLS ClientHello capture | Not attempted against the live binary this pass — only CDP/navigator/header surface was probed | Point `capture_clienthello.py` at a local TLS port and have Lightpanda navigate to it |
| Obscura live probe run | No standalone Obscura source/binary checkout found locally (`find ~/projects -maxdepth 1 -iname "*obscura*"` → only `obscura-benchmark`, which contains benchmark *results about* Obscura, not the engine itself) | Clone `h4ckf0r0day/obscura`, build, drive its CDP surface |
| webfold rustls (no-proxy) ClientHello capture | Would require a full `cargo build` of the `webfold`/`transport` crates just to issue one HTTP request at the capture listener — heavy path for a claim already settled by source trace | Build `webfold` from source (not the installed `~/.cargo/bin/webfold`, which is a released binary, not guaranteed to match the checked-out source tree bit-for-bit) and point `fetch_via_transport` at the capture listener |
| Real anti-bot-vendor scoring (Cloudflare/DataDome/PerimeterX-class) for any engine | Out of scope for this task's ground truth and would mean sending live traffic to third-party production detection systems without an engagement authorizing that | A scoped, authorized red-team engagement against a specific target, not a local repo evidence pass |
| IP/behavioral dimensions (mouse/scroll simulation, timing jitter, proxy rotation quality) | Not fingerprint-level; no code path found in webfold for synthetic input events this pass | Dedicated behavioral-fingerprinting test harness, separate from this static+CDP pass |
| HTTP/2 pseudo-header order, any engine | Needs a TLS-terminating H2 server with a trusted local certificate | Out of scope for this pass; flagged, not faked |
