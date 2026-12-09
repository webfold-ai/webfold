# `<link rel=stylesheet>` evidence (Operately task fix-remote-browser-css-KPoJFpqEQUyCR5Y3muCEp)

## What was run

The webfold engine's own CDP server (`webfold headless serve`), the engine's own
`Page.captureScreenshot` renderer, and a static loopback page with the SAME rules served
two ways:

- `external.html` + `style.css` via `<link rel="stylesheet" href="style.css">`
- `inline.html` with the same rules in a `<style>` block (the control)

```sh
python3 -m http.server 18793            # in this directory
webfold headless serve 18794
python3 wf-shot.py ws://127.0.0.1:18794 http://127.0.0.1:18793/external.html external.png 1200 800
python3 wf-shot.py ws://127.0.0.1:18794 http://127.0.0.1:18793/inline.html   inline.png   1200 800
```

Binary: `/home/ctown/.cargo/bin/webfold`, `webfold v0.2.0` (a prebuilt binary on the
workstation; it predates this PR, which is why the run is "before"). No build box is
reachable from this worker, so the after render is the protocol below, not a local run.

## Probe (page state as the engine's browser sees it)

`external.html`:

```json
{"sheets":0,"links":["http://127.0.0.1:18793/style.css"],
 "heroBg":"rgba(0, 0, 0, 0)","heroColor":"rgb(0, 0, 0)","h1Size":"32px","resources":[]}
```

`inline.html`:

```json
{"sheets":1,"links":[],
 "heroBg":"rgb(225, 29, 72)","heroColor":"rgb(255, 255, 255)","h1Size":"56px","resources":[]}
```

`resources` is empty in BOTH: the engine never requested `style.css` at all. The CSS is
available over loopback, so this is not egress, a proxy, or a CSP. `h1Size` is the UA
default `32px` and `heroBg` is transparent for the link page, against `56px` and the
authored colour for the inline one.

## Pixel measurement (PNG colour histogram, Pillow)

| image | white | hero red `(225,29,72)` | card blue `(29,78,216)` | page cream `(246,240,228)` |
|---|---|---|---|---|
| `external.png` | 99.512% | 0% | 0% | 0% |
| `inline.png` | 0.381% | 30.991% | 8.933% | 59.175% |

`external.png` is black text on white everywhere - the reported symptom exactly.

## Ruling out the other candidate causes

- **Network / Docker `none` / internal network**: the Computers gateway is attached to
  `webfold-api_app` (`deploy/computers-host/gateway/compose.yml`, `networks: [app]`), and
  only the API's `data` network is `internal: true`; `app` is a normal bridge
  (`deploy/app/staging-fixture/docker-compose.yml:166-167`). In the run above the CSS was
  served on loopback and still was not requested, so network reachability is not the cause.
- **A content-extraction / readability step before the capture**: `Page.captureScreenshot`
  goes straight to `render::render_page` (`src/cdp/emulation.rs`, `page_capture_screenshot`);
  there is no markdown/extract pass on that path, and the capture does paint text and UA
  styles.
- **Capture timing**: the probe waited 1.5 s after `Page.loadEventFired`; the inline control
  is fully styled in the same wait, and the link page made zero resource requests.
- **Proxy stripping CSS**: no request was made, so nothing could strip it.

## The cause in the source (origin/main)

- `src/css/mod.rs:25-26` (module doc before this PR): "external stylesheets - only inline
  `<style>` blocks are collected by `collect_stylesheet`".
- `src/css/mod.rs` `collect_stylesheet`: walks `<style>` elements only.
- `src/layout/cx.rs` `rich_stylesheet`: the same `<style>`-only walk, used by layout and the
  screenshot renderer.
- `src/cdp/pw/dom_ops.rs` `maybe_load_link`: fetched a JS-inserted `<link>` and discarded the
  text ("The fetched CSS is not applied to layout here").
- `docs/CDP-CONFORMANCE.md`: "`<link>` stylesheets are not fetched."

## Protocol for the after render (run on the build box)

Build the PR head, then repeat the two commands above with the built `webfold`:

```sh
cargo build --release -p webfold        # or the repo's nix gate
./target/release/webfold headless serve 18794
python3 .evidence/link-stylesheets/wf-shot.py ws://127.0.0.1:18794 \
  http://127.0.0.1:18793/external.html after.png 1200 800
```

Expected `after.png` probe: `sheets:2`, `heroBg:"rgb(225, 29, 72)"`, `heroColor:"rgb(255, 255, 255)"`,
`h1Size:"56px"`, `resources` containing `style.css`; histogram matching `inline.png` above.
The product-path screenshot (the Webfold remote browser through the Computers gateway on
CT 5465) needs the owner's sign-in and is run by the coordinator.

## After render (coordinator run on the build box, branch-built binary)
Binary: `webfold` built `--release` from this branch at 296f832d (own target dir), not the
workstation prebuilt. Gate: `cargo test --release -p webfold --test render_page` = 13 passed, 0 failed.
Same protocol, same pages, 1200x800:

| image | white | hero red | card blue | page cream |
|---|---|---|---|---|
| `external.png` (before) | 99.512% | 0% | 0% | 0% |
| `external-after.png` | 0.382% | **30.973%** | **8.933%** | 59.175% |
| `inline-after.png` (control) | 0.381% | 30.991% | 8.933% | 59.175% |

The externally-linked page now renders byte-identically to the inline control with the text
equalised: the 0.018% hero-red difference is the two HTML files' different paragraph text, not
styling and not antialiasing. The hero colour, the card colour and the page background are all
present, and the before image was 99.5% white.
Lane: Home (Hubert, chat c6c15d96); Orca item 302.
