# a11y-live

A live accessibility audit over CDP, scored against defects seeded into fixtures, run on Chrome and on webfold. Rust port of the former
`bench/tests/a11y-live/run.py` (raw CDP over `tokio-tungstenite`; no Python, no puppeteer).

```
cargo build --release -p a11y-live
CHROME_BIN=/path/to/chrome WEBFOLD_BIN=/path/to/webfold target/release/a11y-live [--json out.json] [--caretaker out.json] [--fixtures DIR]
```

`CHROME_BIN` and `WEBFOLD_BIN` are each optional (the lane runs the engines that are set; Chrome is started `--headless=new --no-sandbox`).
`--fixtures` defaults to `fixtures/` next to this crate; `fixtures/expected.json` lists the seeded defects. `recorded/out-2026-10-29.json` is the
`--json` output of the Python original from the 2026-10-29 run (its trap messages are worded slightly differently from the final Python and the Rust port;
rule, sc, level, severity, confidence and selector are identical).

**Why.** The static audits (webfold's `webfold.auditAccessibility`, ptyktos-qa's `audit_rendered`) read the DOM and CSS. They cannot press a
key or look at a screenshot, so a keyboard trap (2.1.2) is "advisory", visible focus (2.4.7) is partial and mouse-only controls (2.1.1) are
missed. caretaker gates merges on deterministic findings only (`include_advisory = false`), so those cases never block anything. An engine that
runs the page can check them for real. This lane does that with standard CDP commands, so the same code runs on Chrome and webfold:

| SC | check |
|---|---|
| 2.1.2 / 2.1.1 | press Tab through the page and record `document.activeElement`: a small cycle that never reaches a tabbable element is a trap; an element never reached is unreachable |
| 2.4.7 | screenshot the element's neighbourhood focused and not focused; no pixel change means no visible indicator |
| 2.1.1 | `DOMDebugger.getEventListeners`: a click listener on something that cannot take focus |
| 4.1.2 | `Accessibility.getFullAXTree`: an interactive node with an empty name |
| 2.5.8 | `getBoundingClientRect` of each tab stop under 24 x 24 CSS px |

Findings use caretaker's `a11y` envelope shape (`rule`, `sc`, `level`, `severity`, `confidence`, `selector`, `message`), all `deterministic`.
`--caretaker out.json` writes them as a `caretaker.qa-report` envelope (schema 1.0, format `caretaker_qa` in `qa-checks.toml`); that file was parsed and validated with
`caretaker-domain`'s own `QaRunReport` (a throwaway crate, 8 findings), not with caretaker's gate.

## Result (2026-10-29)

Six fixtures, eight seeded defects (`fixtures/expected.json`): a keyboard trap that hides a control, an `outline:none` button among three that show
focus (one through `box-shadow`), a div with a click listener, an unnamed button and an unlabelled input, a 10 px target, and a clean page.

| | seeded defects found | outside the seeded list |
|---|---:|---:|
| Chrome (live checks) | 8 of 8 | 0 |
| webfold (live checks) | 8 of 8 | 0 |
| webfold static audit, all findings | 4 of 8 | 7 |
| webfold static audit, deterministic only | 4 of 8 | 4 |

The two engines agree exactly on all six fixtures. The static audit finds the unnamed controls, the tiny target and the `outline:none` button, and misses the
keyboard trap, the unreachable control and the mouse-only control. Its "outside the seeded list" findings (bypass blocks, a label-in-name on an `aria-label` button, an unnamed
dialog) are real observations the fixtures did not seed, not necessarily wrong.

**Limits.** Eight seeded defects in six tiny pages measure whether the mechanism works, not how it behaves on real sites. The trap detector assumes a
trap is a cycle of at most two controls. Visible focus compares pixels, so a page that changes only something outside the 8 px margin looks invisible.
Contrast and the other static rules are not re-done live.

## What building it found in webfold

Both were fixed as part of this lane, with tests (`bench/tests/cdp_input.rs`, `bench/tests/render_outline.rs`):

* `preventDefault()` on a Tab `keydown` was ignored, so a dialog that manages focus itself was escaped on the next key. Chrome stays inside (`t1,t2,t1,...`).
  The same fix stops a prevented key from typing its character.
* No `:focus` styling or `outline` was painted at all: a screenshot did not change when an element took focus. `outline` (with `-width/-style/-color/-offset`) is
  now parsed and painted, `:focus`, `:focus-visible` and `:focus-within` match the focused element in the renderer, and a focused element the page left
  unstyled gets a dark 2 px ring as in Chrome.

## What it does not cover

Real sites, contrast and the other static rules, shift-Tab, and any engine other than Chrome and webfold. The static comparison rows need a webfold
that answers `webfold.auditAccessibility`.

## Port parity (2026-11-04)

Python original and Rust port were run back to back with the same Chrome (chromium-1194) and the webfold binary at hand: both reported Chrome 8 of 8,
webfold 8 of 8, engines agreeing on 6 of 6 fixtures, static audit 4 of 8 (7 findings outside the seeded list; 4 deterministic only). The `--json`
files agreed on rule, sc, level, severity, confidence, selector and message for every finding of every engine and fixture. The Python was then deleted.
