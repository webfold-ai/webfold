# Browser stealth surfaces — threat model

Evidence discipline follows `bench/competitive/CONTRACTS.md`: every row is
**MEASURED** (captured live, this pass, reproducible via `bench/stealth/PROBES/`),
**CONFORMANCE** (verified by reading the source, not a live run), **DIRECTIONAL**
(consistent with public bench/docs/behavior but not independently reproduced here),
or **UNMEASURED** / **BLOCKED** (attempted, could not be measured — reason given).

No number in this document is invented. Where a claim could not be measured,
it says so.

## Engines in scope

| Engine | What it actually is | Source used |
|---|---|---|
| **webfold (native fetch)** | Plain HTTP fetch + HTML parse, no JS execution. Header-level spoofing only. | `/home/ctown/projects/webfold/src/fetch.rs` |
| **webfold (headless/CDP)** | webfold's own JS/DOM engine (`lift` term-rewriting interpreter, `src/dom`, `src/layout`, `src/cdp`), exposed over a real CDP websocket. **Not** a Chromium wrapper. | `/home/ctown/projects/webfold/src/headless.rs`, `src/cdp.rs`, `src/engine.rs` |
| **Lightpanda** | Standalone Zig browser engine, real V8 JS engine, own CDP surface. No built-in anti-detection features. | `/home/ctown/projects/lightpanda` source + a live-run nightly binary, this pass |
| **Obscura** | Rust headless engine using its own DOM/JS execution ("post-JavaScript DOM" per its own README), TLS impersonation via `wreq`. | `/home/ctown/projects/obscura-benchmark/README.md` |
| **Chromium-via-CDP baseline** | Real `chromium` 149.0.7827.102 (system package), headless, CDP-driven. Ground truth for "what a real Chrome ClientHello / navigator surface looks like." | live capture, this pass |

---

## 1. TLS client fingerprint shape

| Engine | Library | Ciphers/curves controllable? | GREASE | Measured JA3 | vs. real Chromium JA3 |
|---|---|---|---|---|---|
| webfold, proxy path | curl 8.15.0 / OpenSSL 3.5.6, cipher+curve list from `TlsProfile::chrome_145()` (`stealth.rs:341-347`, applied at `headless.rs:607-613`, only reached when `proxy.is_some()` — `headless.rs:453-475`) | **No — curl refuses to start at all.** See §1a: this exact invocation was reproduced **four separate times** this investigation with byte-identical output; it is not a fluke. | n/a — no ClientHello is ever sent | **n/a — connection never happens.** `bench/stealth/PROBES/tls_curl_stealth_profile.json` is empty. | n/a |
| webfold, default no-proxy path | `transport` crate, `native` feature = **rustls 0.23 + ring** (`/home/ctown/projects/transport/Cargo.toml:13,25,35`) | Not controllable by `TlsProfile` at all — `TlsProfile`/`curl_args()` are never called on this path (traced `headless.rs:453-479`: the `proxy.is_none()` branch calls `fetch_via_transport`, which never touches `stealth::TlsProfile`) | rustls does not send Chrome-style GREASE | **UNMEASURED** — capturing rustls's actual ClientHello would require reaching this exact function independent of the curl fallback; not attempted this pass | rustls's fixed, small TLS1.3-first cipher list is trivially distinguishable from BoringSSL/Chrome by any JA3-based classifier — a structural mismatch, not one config could fix |
| webfold `fetch` CLI | plain curl, zero stealth args (`main.rs:444-457`) | n/a — no spoofing attempted, by design | none | `7587a1ac9a4f17b4e4e5fe226716f4df` | Different from Chrome (expected — this path makes no stealth claim) |
| Lightpanda | **UNMEASURED** — TLS capture not attempted against the live binary this pass (only its CDP/navigator surface was probed, see §5) | — | — | — | — |
| Obscura | `wreq` (BoringSSL-based Chrome TLS impersonation per its own design; not independently verified in this pass — see RESULTS.md) | — | — | — | — |
| Chromium (reference) | BoringSSL, real Chrome 149 | N/A — this *is* the target shape | **Present** (MEASURED: GREASE cipher `0x8a8a`, GREASE extension/curve `0xfafa`/`0x1a1a`) | `a2fa9cdaedbb51a3471640a01ad69be4` | — (reference) |

### §1a. The proxy-path TLS spoof doesn't run at all — curl rejects it (MEASURED)

Captured locally via `bench/stealth/PROBES/tls_capture.py` (raw TCP listener, no
third-party service, no completed handshake needed — the ClientHello arrives
before any server response). The literal `--ciphers`/`--curves` string that
`TlsProfile::chrome_145().curl_args()` (`stealth.rs:341-354`) produces was
run against real curl **four separate times across this investigation**
(three by this session directly, once more just now as a final check before
committing), with byte-identical output every time:

```
$ curl --ciphers="TLS_AES_128_GCM_SHA256:TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:...:AES128-SHA:AES256-SHA" --curves="X25519:secp256r1:secp384r1" https://target/
curl: option --ciphers=...: is unknown
```

Root cause: `stealth.rs:343` builds **one** `--ciphers=` string that mixes
TLS 1.3 ciphersuite names (`TLS_AES_128_GCM_SHA256`) with TLS ≤1.2 OpenSSL
names (`ECDHE-ECDSA-AES128-GCM-SHA256`). curl's `--ciphers` flag maps to
OpenSSL's `SSL_CTX_set_cipher_list`, which governs the TLS ≤1.2 list only —
TLS 1.3 suites must go through the separate `--tls13-ciphers` flag
(`SSL_CTX_set_ciphersuites`). curl's argument parser rejects the combined
string outright as an unrecognized option value before any network activity
happens. `TlsProfile.sigalgs` (`stealth.rs:337,345`) is computed but never
passed to curl at all either way — `curl_args()` (`stealth.rs:349-354`)
only emits `--ciphers`/`--curves`; that field is dead regardless of the
above bug.

**Net effect: the one code path in webfold where TLS-fingerprint spoofing
is wired up doesn't produce a wrong fingerprint — it produces no fetch at
all.** `fetch_with_curl` (`headless.rs:590-623`) returns
`Err(format!("curl exit {}: {}", ...))` on this failure, meaning any real
`proxy` + `stealth` request in webfold today fails outright rather than
degrading to an unspoofed-but-working request.

*A note on the general shape of Chrome-parity, independent of this bug*:
even a corrected cipher-string split would not be sufficient for JA3
parity. curl/OpenSSL has no flag for TLS *extension order* (a JA3
component) and no mechanism to add Chrome's per-connection GREASE values
to ciphers/extensions/curves/versions — both are properties of the linked
TLS library, not curl configuration surface. Real Chromium's own extension
order additionally varies connection-to-connection (GREASE-driven
randomization is part of Chrome's anti-ossification design), so "matching
Chrome's JA3" isn't a single fixed target to hit even in principle via a
non-BoringSSL client.

---

## 2. HTTP/2 settings + header order

| Engine | H2 support | Header order control | Citation |
|---|---|---|---|
| webfold (native fetch) | Uses `transport`'s HTTP client; no explicit H2 SETTINGS-frame spoofing found in `fetch.rs` (CONFORMANCE — grepped for `http2`/`h2`/`SETTINGS`/`:authority` in `fetch.rs`/`cdp.rs`, zero hits) | Static header set built in order: `User-Agent, sec-ch-ua*, Accept-Encoding, Accept-Language, Cache-Control, Pragma, Upgrade-Insecure-Requests, Sec-Fetch-*` (`fetch.rs:244-276`) — order is whatever `transport::http_types::HeaderMap::insert` preserves, not verified to match Chrome's actual wire order this pass. `Accept-Encoding: identity` (`fetch.rs:250`) is itself a tell — real Chrome always advertises `gzip, deflate, br, zstd`. | `fetch.rs:244-276` |
| Lightpanda | MEASURED (live binary, `echo-headers` fixture): sends `accept-encoding: deflate, gzip, br` (order/set differs from Chrome's `gzip, deflate, br, zstd` — no zstd), `user-agent: Lightpanda/1.0` (does not impersonate Chrome), `sec-ch-ua: "Lightpanda";v="1"` (self-identifies honestly rather than spoofing), full `Sec-Fetch-*` set present and Chrome-shaped (`site/mode/user/dest`) | `bench/stealth/PROBES/results/lightpanda.cdp.json` → `echo-headers` probe | — |
| Obscura | Not established this pass | Not established this pass | — |
| Chromium (reference) | Real Chrome H2 SETTINGS + real Chrome header order (Chrome sends pseudo-headers `:method,:authority,:scheme,:path` in that order, then real headers) | ground truth | — |

HTTP/2 pseudo-header order for any engine: **UNMEASURED** — would require a
TLS-terminating H2 server with a trusted local certificate; out of scope for
this pass. Flagged rather than faked.

---

## 3. navigator/window/CDP-observable artifacts

MEASURED via `bench/stealth/PROBES/probe_page.py` + `cdp_probe.py`
(`bench/stealth/PROBES/results/chromium.cdp.json`) for Chromium, and via
`bench/stealth/PROBES/diag_cdp.py` + `engine_isolation/*.html` for webfold (webfold's
engine could not complete a page load of the full fingerprint probe — see
below and RESULTS.md). See §5 for Lightpanda's measured values.

| Property | Chromium (MEASURED) | webfold headless/CDP (MEASURED) | Lightpanda (MEASURED, §5) |
|---|---|---|---|
| `navigator.webdriver` | `false` (headless Chrome 149 no longer sets this true by default under `--headless=new` without a real automation extension) | **Could not be observed via the full probe page** — reading it inside any page script that then does a *non-literal* DOM write crashes navigation (see §3a) | `false` |
| `window.chrome` | present (`hasChrome: true`), `chrome.runtime.id: null` | not reached | absent (`chromeObjectPresent: false`) — Lightpanda doesn't attempt to look like Chrome at all |
| `navigator.plugins` | 5 built-in PDF-viewer-style entries | not reached | 0 (`pluginCount: 0`) |
| Selenium/CDP automation artifacts (`cdc_*`, `__webdriver*`, `__selenium*`) | none found | not reached | none found (`automationMarkersFound: []`, `cdcStyleKeysFound: []`) |
| `document.documentElement.getAttribute('webdriver')` | `null` | not reached | not tested |

### §3a. webfold's engine cannot execute the stealth injection mechanism at all (MEASURED)

Isolated with three minimal pages in `bench/stealth/PROBES/engine_isolation/`,
driven through webfold's own live CDP server (`webfold headless serve
<port>`, both with and without `--stealth` — identical failure in both
configurations, so this is not stealth-specific, it's foundational).
Reproducible via `bench/stealth/PROBES/run_engine_isolation.py`; raw output in
`bench/stealth/PROBES/results/engine_isolation.json`:

1. `no_webdriver.html` — `document.title = "OK_NO_WEBDRIVER";` (a JS literal
   assignment). **Succeeds.** `Page.navigate` returns 200, `document.title`
   correctly reads back `"OK_NO_WEBDRIVER"`.
2. `read_webdriver.html` — `document.title = "OK_READ_WEBDRIVER:" +
   navigator.webdriver;` (a non-literal, computed assignment).
   **`Page.navigate` errors**: `"script error: lift stmt: unsupported DOM
   assignment value for document.title"`. webfold's `lift` compiler can only
   "lift" *literal* values into DOM-backed property writes at page-load
   time — any computed expression on the right-hand side aborts the whole
   navigation.
3. `define_webdriver.html` —
   `Object.defineProperty(navigator,'webdriver',{get:function(){return
   undefined;}});` (the exact construct all 12 of stealth.rs's spoof
   functions use — `navigator_spoof`, `screen_spoof`, `battery_spoof`, etc.,
   all call `Object.defineProperty` on `navigator`/`screen`/a prototype).
   **`Page.navigate` errors**: `"script error: eval stmt: cannot apply
   function to Str(\"navigator\")"`.

**Conclusion (MEASURED): `Object.defineProperty` against DOM-backed objects
is not supported by webfold's own JS engine at all.** This means none of the
12 `StealthFlag` spoofs in `stealth.rs` could ever execute successfully via
webfold's native headless/CDP path, independent of the separate SyntaxError
bug in `navigator_spoof()` itself (§4). The SyntaxError bug would only
matter if webfold's CDP endpoint were used purely as an HTML source for a
*different*, real JS-engine-bearing browser to render — webfold's own engine
cannot reach the point of even parsing that script, because it fails
earlier, on the very first `Object.defineProperty` call other real-world
anti-bot scripts also make routinely (not just stealth.rs's own).

---

## 4. webfold's own stealth engine — what's implemented vs. what's live (CONFORMANCE, verified by source read + execution test)

Source: `/home/ctown/projects/webfold/src/stealth.rs` (387 lines, read in full).

| StealthFlag | Spoof implemented? | Actually reachable in a live run? |
|---|---|---|
| `Navigator` (`stealth.rs:31,202-212`) | Yes — webdriver/plugins/languages/platform override | **No** — `navigator_spoof()` (`stealth.rs:202-212`) contains a malformed statement at line 208: `navigator.k__oldQuery=window.navigator[''''].constructor.prototype.querySelector;` — `['''']` is two adjacent string literals with no operator, a hard `SyntaxError`. MEASURED: reproduced verbatim with `node --check`, confirmed `SyntaxError: Unexpected string`. Because `injection_script()` (`stealth.rs:152-200`) concatenates every enabled flag's script into **one** parsed unit before wrapping it in a single IIFE, this SyntaxError aborts parsing of the *entire* injected script — enabling `Navigator` breaks every other enabled spoof too, not just its own. |
| `Canvas` (`stealth.rs:214-228`) | Yes — `getImageData`/`measureText` noise | Only if `Navigator` is disabled (see above); also unreachable via webfold's own engine (§3a) |
| `WebGl` (`stealth.rs:230-246`) | Yes — vendor/renderer spoof + `readPixels` noise | Same caveats as Canvas |
| `WebRtc` (`stealth.rs:248-255`) | Yes — IP leak prevention via SDP rewrite | Same caveats |
| `Audio` (`stealth.rs:257-266`) | Yes — `getChannelData` noise | Same caveats |
| `WebGpu` (`stealth.rs:32`) | **No** — flag declared in the enum, but no `webgpu_spoof()` method exists, `injection_script()` has no `if self.has(StealthFlag::WebGpu)` branch, and `enable_all()` (`stealth.rs:82-100`) omits it from its own list of 12. Dead flag. | N/A |
| `Screen` (`stealth.rs:268-277`) | Yes — fixed 1920×1080 | Same caveats as Canvas |
| `Battery` (`stealth.rs:279-289`) | Yes | Same caveats |
| `Fonts` (`stealth.rs:291-295`) | Yes (stub — `document.fonts.query` → empty) | Same caveats |
| `Timezone` (`stealth.rs:297-302`) | Yes — pins `America/New_York` | Same caveats |
| `Geolocation` (`stealth.rs:304-310`) | Yes — pins NYC coords | Same caveats |
| `Performance` (`stealth.rs:312-316`) | Yes — `performance.now()` drift | Same caveats |
| `ChromeRuntime` (`stealth.rs:318-323`) | Yes — stub `window.chrome.runtime.id` | Same caveats |

**Wiring gap (CONFORMANCE, traced call chain):** the CLI's live CDP server —
`webfold headless serve <port> --stealth`, the mode explicitly advertised in
its own startup banner for Puppeteer/Playwright (`main.rs:1020-1021`) —
constructs `StealthConfig::new()` (all flags off) and never calls
`.enable_all()` (`main.rs:1016-1018`), unlike the one-shot `webfold headless
run <url> --stealth` path, which correctly calls `.stealth(true)` →
`enable_all()` (`main.rs:995-996`, `headless.rs:60-66`). `StealthConfig::is_enabled()`
(`stealth.rs:106-108`) returns `false` for an empty flag set, so
`inject_stealth()` (`headless.rs:663-674`) skips injection entirely.
**On the one integration surface external tools actually connect to,
`--stealth` is a no-op.**

---

## 5. Lightpanda (MEASURED — live binary run this pass)

Source: `/home/ctown/projects/lightpanda` (Zig checkout, read-only, for
architecture) + a `1.0.0-nightly.9909+f086b75d5` nightly binary obtained and
run locally this pass (`bench/stealth/PROBES/results/lightpanda.cdp.json`, CDP
server started with `lightpanda serve`, driven with the same CDP-probe
methodology used against bench/webfold/Chromium).

- **JS engine**: real V8 (build.zig.zon pins a V8 dependency) — a
  general-purpose JS engine, unlike webfold's `lift` term-rewriter. This is
  *why* Lightpanda doesn't hit webfold's `Object.defineProperty` failure
  class (§3a) — it wasn't independently re-tested with the engine_isolation
  pages this pass, but structurally there's no reason a real V8 build would
  reject that construct.
- **No built-in bench/stealth/anti-detection layer.** Lightpanda doesn't try to
  look like Chrome — it self-identifies honestly: `userAgent:
  "Lightpanda/1.0"`, `product: "Gecko"`, `vendor: ""`,
  `sec-ch-ua: "Lightpanda";v="1"`. A site checking UA/client-hints against a
  Chrome allowlist would flag this instantly; a site only checking for
  automation *artifacts* (webdriver flag, cdc_ properties, headless UA
  substring) would see nothing suspicious, because there's nothing to hide —
  it isn't pretending.
- **MEASURED navigator/window surface** (`nav-identity` + `automation-artifacts`
  probes): `webdriver: false`, zero automation markers, zero `cdc_`-style
  keys, `chromeObjectPresent: false`, `chromeRuntimePresent: false`,
  `userAgentHasHeadless: false`, `hardwareConcurrency: 4`, `deviceMemory: 8`.
- **MEASURED canvas/WebGL**: canvas 2D supported (114-byte data URL — very
  short, itself a possible tell vs. a real GPU-backed canvas render); **WebGL
  not supported** (`webglSupported: false`) — a real fingerprinting script
  branching on WebGL availability would immediately flag this as non-browser
  or a stripped-down environment.
- **MEASURED headers** (`echo-headers`): `accept-encoding: deflate, gzip, br`
  (Chrome sends `gzip, deflate, br, zstd` — different set/order, no zstd);
  full `Sec-Fetch-*` set present and Chrome-shaped.
- **TLS**: **UNMEASURED** this pass — only the CDP/navigator/header surface
  was probed against the live binary, not its outbound TLS ClientHello.
- Its CDP server enforces a websocket Origin check (a connection attempt
  with a self-matching Origin header was rejected — logged in
  `raw/lightpanda-serve.log`) — a minor operational note for anyone driving
  it programmatically, not a stealth finding.
- Net read: Lightpanda doesn't attempt to *impersonate* Chrome at all (no
  Chrome UA, no `window.chrome`, honest client-hints) — its stealth posture
  is "nothing to detect because nothing is hidden," which defeats
  automation-artifact checks (no `cdc_`, no `webdriver:true`) but fails
  outright against any UA/client-hint allowlist or a WebGL-presence check.

---

## 6. Obscura

Source: `/home/ctown/projects/obscura-benchmark/README.md` (Obscura's own
source is not checked out locally — only its benchmark harness's
description of it).

- Per its own README: a Rust headless engine that "runs real JavaScript...
  and builds a live DOM" but does no visual rendering/layout/paint — a
  DOM+JS execution engine without a renderer, not a pure HTTP client.
- TLS impersonation via `wreq` (a BoringSSL-based Rust HTTP client
  purpose-built for browser TLS impersonation), per `stealth.rs`'s own
  comment (`stealth.rs:331-332`: "Obscura uses wreq for Chrome TLS profile").
  This was not independently re-verified against Obscura's own source in
  this pass (no local checkout of the engine itself) — **DIRECTIONAL**,
  sourced from webfold's own code comment plus `wreq`'s known public
  purpose, not a live capture of Obscura's actual ClientHello.
- **BLOCKED** for a live probe this pass: no standalone Obscura
  source/binary checkout exists locally — only `obscura-benchmark`, which
  contains benchmark *results about* Obscura (produced elsewhere), not the
  engine to run.

---

## 7. IP/behavioral dimensions (not fingerprint-level)

Out of scope for a live measurement this pass (would require actual proxy
infrastructure / real-traffic behavioral testing against a live anti-bot
vendor, which this task's ground-truth list does not include and which would
risk testing against production third-party systems without authorization).
Noted as **UNMEASURED** for all four engines: request timing/jitter
patterns, mouse/scroll simulation, IP reputation/proxy rotation. webfold has
no code path for synthetic mouse/scroll events found in `stealth.rs` or
`headless.rs` this pass (CONFORMANCE — absence, not a negative live test).
