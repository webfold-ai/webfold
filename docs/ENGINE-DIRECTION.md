# Engine direction: decisions that bind work in this repository, and the checks that keep them honest

Moved here from private working notes so that anyone changing the engine reads them first. Facts are labelled:
"checked 2026-11-22" was verified against this repository at e85fdeb by the command given; "as of <date>" is from a
dated note and is NOT re-verified. Where a note and the code disagree, the code wins and the disagreement is recorded.

## 1. webfold is a native engine, not a browser wrapper

Owner direction (recorded 2026-08-02 after a session planned "drive real Chrome over CDP", repeated 2026-10-06):
webfold's purpose is a full-capability headless browser (real JS execution, real DOM, enough to deal with anti-bot
challenges) implemented natively in Rust. It is not a driver for Chromium, Chrome, CEF or V8, and it does not shell out to
a browser binary. Reason: a real browser process costs large amounts of RAM per session; avoiding that cost is the point.

Apply it:

- Build on the native engine (`src/engine.rs`, `dom.rs`, `lift.rs`, `substrate.rs`, `syscall.rs`). The engine's own
  header says "No V8, no wasmtime, no interpreter loop" (checked 2026-11-22: `src/engine.rs:5`). That constraint is
  intentional; do not route around it by launching a browser or pulling in a browser-driver crate.
- Checked 2026-11-22 at e85fdeb, over `src/` (including `src/crates/`) excluding tests (`git grep` on `origin/main`): no browser-driver
  crate name (`chromiumoxide`, `headless_chrome`, `fantoccini`, `thirtyfour`) and no browser launch string
  (`--remote-debugging`, `--headless=`, a browser executable name) appears. The only `chrome` or `chromium` hits in `src/`
  are cookie-import keyring labels, a keyword in `lift.rs`, and text. `Command::new` with a literal program in that scope
  names `curl`, `gunzip`, `git`, `python3`, `sleep`, `setsid`, `rustc`, `cargo`, `ldd`, `chroot`, `pgrep` and the OS keyring
  tools; calls that took a variable program were in the `computer-*` and `atspi-perception` crates (since item 267 in `webfold-saas-api`: sandboxed sessions, an
  Xvfb display, a D-Bus daemon, container and micro-VM runtimes, `nft`) and in the MCP and bench binaries. Those are the
  computer-use gateway and tooling, not the page engine; the claim of this section is about the engine in `src/`.
- The README states the one browser-adjacent feature: native `--render` connects to a Chromium that the operator runs,
  over CDP (`WEBFOLD_BROWSER_CDP_URL`); webfold never launches a browser (`docs/BROWSER.md`). Treat that as an
  acquisition option, not as the engine.
- Before calling a module a Chromium wrapper, read its header and grep for `Command::new` and `remote-debugging`. A worker's
  one-line summary ("a real browser process") was once repeated without reading `cdp.rs` and was wrong.

## 2. The headless context and the CDP server stay

Owner decision 2026-10-06: the headless browser must keep rendering, taking screenshots and interacting with pages; do not
gate it behind an opt-in feature or remove it.

- `src/headless.rs` is webfold's own native headless context (goto, content, query, click, DOM, stealth). `src/cdp.rs` is a
  Chrome DevTools Protocol SERVER: "CDP" in this repository means the server side, a compatible subset that lets
  Playwright or Puppeteer drive webfold's engine. Unsupported methods answer `-32601`. Screenshots go through webfold's own
  layout, paint, rasterise and encode pipeline. The consumer `webfold-view` uses `webfold::headless`, so gating it off
  breaks that consumer.
- Sizes in the original note (headless 1,891 lines, cdp 1,130 lines) are stale: at 2026-11-22 `src/headless.rs` is 2,809
  lines and `src/cdp.rs` 505 lines with a `src/cdp/` directory (`wc -l`). The capability authority is now the `match` in
  `dispatch.rs`, queryable at runtime (`webfold.getCapabilities`), measured per client in `docs/CDP-CONFORMANCE.md`, and
  compared with headless Chromium in https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-engine/CHROMIUM-HEADLESS-GAP.md (measured 2026-10-29).
- Known product gap (as of 2026-10-06): screenshot fidelity lacked images, gradients and border-radius. Re-check against
  https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-engine/CHROMIUM-HEADLESS-GAP.md before stating the current gap.

## 3. Anti-bot: fingerprint detection and challenge computation are different problems

When asked why a challenge such as Cloudflare Turnstile is not cleared, separate two problems:

1. Automation or fingerprint detection (is the traffic flagged). `src/stealth.rs` addresses it (TLS profile, canvas, WebGL
   and navigator spoofing), and a native engine carries none of the artifacts of a remote-controlled browser.
2. Computing the challenge proof. Turnstile's challenge computation is WebAssembly. "Real browsers also fail here" is not an
   answer; it defends against the wrong problem.

The note this came from (2026-08-02) said webfold had zero WASM execution. That is stale. Checked 2026-11-22:
`src/wasm.rs` is a hand-rolled WebAssembly MVP decoder and stack-machine interpreter (no `wasmtime` or `wasmer`), the
implementation behind the `wasm.instantiate` and `wasm.call` syscalls in `src/syscall.rs`. Its own header states the scope:
i32/i64/f32/f64 arithmetic, linear memory, globals, structured control flow, direct and indirect calls, one memory and one
funcref table; NOT covered: SIMD, threads/atomics, reference types beyond funcref, exception handling, tail calls,
multi-memory, multi-value block types. The header also says that wiring the JS-level `WebAssembly.*` surface into the
parser and a real `fetch()` in `sys_fetch` were not done when it was written, and that a live Turnstile deployment is not
claimed solved; re-read the header before stating where this stands, and prove any claim against a real challenge.
Do not claim Turnstile solved before it is.

## 4. A module that is not wired in is not a capability

In September 2026 `src/render.rs` (a rasteriser, bitmap font and PNG encoder) was never declared with `mod` and so was never
compiled or run. Wiring it into a real `Page.captureScreenshot` immediately exposed three silent bugs: a glyph bit mask that
could never be set for the left three columns, text drawn as a vertical stack because `y` advanced instead of `x`, and red
and blue swapped when mapping colours. Lesson: when a module looks complete on a read, check that it is declared and reachable
(`grep -n 'mod render' src/lib.rs`; checked 2026-11-22: `pub mod render;` is present) and that a test runs it, before
trusting its comments. Dead code is not corrected by review, only by being run. This is the repository's Definition of
Done, pillar 1, in `AGENTS.md`.

## 5. Release history (as of 2026-09-17; confirm before relying on it)

The first prebuilt-binary release (v0.1.0, with `webfold`, `webfold-mcp` and `flaresolverr` for x86_64 Linux glibc and
static musl) was cut in September 2026 from a private repository; the owner declined to make it public. Things in that note
that no longer match: it recorded a source-available licence (the manifest now says `Apache-2.0`, checked 2026-11-22:
`Cargo.toml` line 6), a Windows build blocked by a Unix-only API in a dependency that has since been replaced, and a GitLab
registry token problem (releases are on GitHub now). macOS was never attempted. Re-verify the build matrix and the release
workflow (`.github/workflows/release.yml`, `package-release.yml`) before stating what ships. The version string was stuck at
"v0.1.0" in that period, so a version string proves nothing about which build you are running: record the source sha and the
binary's sha256 in every test report.
