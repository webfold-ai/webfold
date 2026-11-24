# Stealth parity plan — ranked

Ranked by **detection-surface risk**: how likely a real anti-bot system is to
catch this specific gap, and how many downstream capabilities it blocks.
Every item cites the exact line(s) in `/home/ctown/projects/webfold/src/stealth.rs`
(or the calling code) and the measurement in `bench/stealth/RESULTS.md` that
established it. "Effort" is a rough shape-of-fix estimate, not a schedule.

## Tier 0 — the mechanism doesn't run at all (fix before anything else matters)

### P0.1 — `Object.defineProperty` on DOM-backed objects is unsupported by webfold's own JS engine
**Risk: total.** Every one of the 12 `StealthFlag` spoofs (`stealth.rs:202-323`)
is built on `Object.defineProperty(navigator|screen|prototype, ...)`. MEASURED
(`bench/stealth/PROBES/engine_isolation/define_webdriver.html` via webfold's live
CDP server): `Page.navigate` throws `"eval stmt: cannot apply function to
Str(\"navigator\")"` before the page even finishes loading. This is not a
stealth-specific bug — it's a JS-engine capability gap in webfold's `lift`
interpreter (`src/lift.rs` / `src/dom` / `src/cdp.rs`) that happens to sit
directly under 100% of the stealth surface. No amount of rewriting
`stealth.rs` fixes this; the fix is in the interpreter's DOM-property-write
path. Until this lands, webfold's headless/CDP engine cannot run *any*
`Object.defineProperty`-based script — including many real-world anti-bot
probe scripts that aren't even trying to detect webfold specifically, they
just happen to call `Object.defineProperty` for unrelated reasons (feature
detection, polyfills). Notably, Lightpanda (real V8) and Obscura (real V8,
per its own README) don't have this class of problem at all — see
`SURFACES.md` §5-6. **Effort: engine-level, not stealth-module-level —
largest single fix on this list.**

### P0.2 — `webfold headless serve --stealth` is a no-op on the one path external tools use
**Risk: total, for the primary integration surface.** `main.rs:1016-1018`
builds `StealthConfig::new()` (zero flags) and never calls `.enable_all()`;
compare `main.rs:995-996` → `headless.rs:60-66`, which does. Puppeteer/
Playwright connecting to `ws://127.0.0.1:<port>` (per the CLI's own startup
banner, `main.rs:1020-1021`) get **zero** spoofing regardless of the
`--stealth` flag. MEASURED via direct flag trace + confirmed the constructed
config has an empty `enabled_flags` table (`stealth.rs:57-69`,
`is_enabled()` at `106-108` returns false for it).
**Effort: one line** — `main.rs:1017` should read
`let mut stealth = StealthConfig::new(); stealth.enable_all();` (or expose
per-flag CLI args and call `.enable(flag)` per requested flag). This is the
highest risk-to-effort ratio fix in the whole list — trivial patch, total
functional gap it closes.

## Tier 1 — the mechanism runs but is broken on arrival

### P1.1 — `navigator_spoof()` is a hard JS SyntaxError
**Risk: high**, for any consumer that *isn't* webfold's own broken engine —
i.e. once P0.1/P0.2 are fixed, or for any code path that hands the injected
HTML to a real external browser. `stealth.rs:208`:
```
navigator.k__oldQuery=window.navigator[''''].constructor.prototype.querySelector;
```
`['''']` is two adjacent string literals with no operator — `SyntaxError:
Unexpected string`, MEASURED with `node --check` on the exact generated
string. Because `injection_script()` (`stealth.rs:152-200`) joins every
enabled flag's script into one parsed unit inside a single IIFE, this one
bad line aborts parsing of *everything* — Canvas/WebGL/Audio/etc. all fail
together whenever `Navigator` is also enabled, which it always is under
`enable_all()` (`stealth.rs:82-100` includes it). The existing test at
`headless.rs:1090-1098` only does Rust-string `.contains()` checks — it
never parses the generated JS, so this has never been caught by CI.
**Effort: trivial** — delete the dead line (`k__oldQuery` is never read
anywhere else in the file — grepped, zero other references) and add a
`node --check`-style JS-syntax assertion to the existing test so this class
of bug can't regress silently again.

### P1.2 — TLS "JA3 fingerprint emulation" only executes on the proxy path
**Risk: high**, since the proxy path is the exception, not the default.
`headless.rs:453-479`: `if proxy.is_some() { fetch_with_curl(...) } else {
fetch_via_transport(...) }` — only the curl branch touches
`TlsProfile::curl_args()` (`headless.rs:607-613`). The default (no-proxy)
branch uses the `transport` crate's `native` feature, which is rustls 0.23 +
ring (`/home/ctown/projects/transport/Cargo.toml:13,25,35`) — a TLS stack
with a fixed, small, non-Chrome-shaped cipher list and no GREASE, entirely
outside `TlsProfile`'s control. **Every no-proxy webfold request today
presents a trivially-non-Chrome TLS fingerprint**, independent of any
`StealthFlag`. **Effort: medium** — either (a) route all requests through
the curl path regardless of proxy (perf cost, but consistent fingerprint),
or (b) if `transport`/rustls exposes a custom `ClientConfig` hook, build a
Chrome-shaped cipher/extension list there instead of relying on curl at all
(architecturally cleaner, avoids the curl-vs-Chrome extension-set mismatch
in P1.3 below). (b) is the better fix long-term since it also resolves P1.3.

### P1.3 — even on the proxy path, the resulting JA3 does not match Chrome
**Risk: medium-high** for any adversary specifically fingerprinting via
JA3/JA4 rather than just "is this curl/OpenSSL." MEASURED locally (no third
party — `bench/stealth/PROBES/capture_clienthello.py`): webfold's proxy-path JA3
(`dd10221544ad1e67215a69b9bac18d81`) ≠ real Chromium 149's JA3. Root causes,
all structural to the curl+OpenSSL approach, none fixable by editing
`TlsProfile`'s string fields alone:
  - TLS1.3 suite order is OpenSSL's own default, not `TlsProfile`'s
    (`--ciphers` doesn't govern TLS1.3 suite selection in OpenSSL).
  - Extension set/order is a property of the linked TLS library, not
    something `--ciphers`/`--curves` can touch — bench/webfold/curl is missing
    Chrome-specific extensions entirely (ECH `65037`, ALPS `17613`, SCT `18`,
    session_ticket `35`) and sends several OpenSSL-only ones Chrome doesn't.
  - Point formats: curl sends `[0,1,2]`, Chrome sends `[0]` only.
  - **Zero GREASE** — curl has no mechanism to inject Chrome's
    per-connection GREASE values into ciphers/extensions/curves/versions;
    real Chrome always has them (and even randomizes extension *order* per
    connection — measured this pass, see RESULTS.md §1). This alone is a
    strong non-Chrome signal to any JA3/JA4-aware classifier.
  - `TlsProfile.sigalgs` (`stealth.rs:337`, computed at `345`) is dead —
    `curl_args()` (`stealth.rs:349-354`) never emits it.
**Effort: high** — true Chrome JA3 parity via curl/OpenSSL is not really
achievable (OpenSSL's ClientHello shape is architecturally different from
BoringSSL's); this needs either a BoringSSL-based client (what Obscura does
via `wreq`, per its own stealth.rs comment) or a TLS library that exposes
raw extension-order + GREASE control (rustls does not; a hand-rolled
ClientHello writer would). This is the single most expensive item on the
list and should be scoped as its own project, not folded into a stealth.rs
patch.

## Tier 2 — implemented, correctly wired, would need to survive P0/P1 first

Once P0.1/P0.2/P1.1 are fixed, these already-implemented spoofs
(`stealth.rs`) become live and are reasonable as-is:

- `Screen` (`stealth.rs:268-277`) — static 1920×1080 fixed value, low risk of
  being wrong, low effort to adjust to a distribution instead of one constant.
- `Battery`, `Fonts`, `ChromeRuntime` — stub-quality but functionally
  adequate for what they claim to do.
- `Timezone`/`Geolocation` — hardcoded to `America/New_York` / NYC coords
  regardless of `platform`/`chrome_major` config (`stealth.rs:297-310`) —
  a real page can cross-check IP-geolocation against these constants and
  catch a mismatch; low effort to parameterize.
- `Canvas`/`WebGl`/`Audio` noise functions — reasonable approach (small
  per-call jitter), not verified against a real fingerprinting library's
  clustering threshold this pass (UNMEASURED — would need a live run against
  e.g. FingerprintJS, out of scope here).

## Tier 3 — declared but not implemented

### P3.1 — `StealthFlag::WebGpu` is dead
`stealth.rs:32` declares the flag; no `webgpu_spoof()` exists;
`injection_script()` (`stealth.rs:152-200`) has no branch for it;
`enable_all()` (`stealth.rs:82-100`) doesn't include it in its own list of 12
flags it turns on. **Risk: low today** (WebGPU fingerprinting is not yet as
widely deployed as canvas/WebGL), **rising** as WebGPU adoption grows.
**Effort: medium** — needs a `WebGpu.getPreferredCanvasFormat`/adapter-info
spoof analogous to `webgl_spoof()`.

### P3.2 — profile rotation only varies the Chrome version tuple
`rotated_profile()` (`stealth.rs:377-386`) rotates through 8 `(major, minor,
build, patch)` tuples (`chrome_profile()`, `stealth.rs:363-375`) but does not
vary `platform`, canvas/WebGL noise seed, or any other per-profile axis — a
tracker correlating "same canvas noise fingerprint, 8 different UA strings"
across requests would still cluster them as one actor. **Risk: medium** for
any adversary doing cross-request correlation rather than single-request
fingerprinting. **Effort: medium** — extend the profile tuple to also vary
platform and seed the noise functions per-profile.

## Priority order (do these in this sequence)

1. **P0.2** (one-line fix, closes the "the flag literally does nothing on
   the live server" gap — ship this first, today)
2. **P1.1** (delete one dead/broken line, add a JS-syntax test — trivial,
   unblocks every other spoof from at least *parsing*)
3. **P0.1** (engine-level `Object.defineProperty` support — the real
   unlock; without it, #1 and #2 only matter for external-browser consumers
   of webfold's HTML, not webfold's own CDP surface)
4. **P1.2** (stop TLS spoofing from being proxy-gated)
5. **P3.1** (WebGPU spoof, before it becomes a bigger detection vector)
6. **P1.3** (Chrome-accurate JA3 — largest, most architectural, do last or
   as a separate project scoped around a BoringSSL/raw-ClientHello client)
7. **P3.2**, Tier 2 polish (timezone/geo parameterization, profile-rotation
   diversity) — lowest urgency, highest polish value once the above land.
