# Desktop perception lane

The desktop lane is no longer an external project to evaluate: it is part of this repository.
What was `AT-SPI2-cua` lives in [`src/crates/`](../src/crates) and is documented in
[`docs/desktop/`](desktop/README.md).

| Lane | What drives it | Where |
|---|---|---|
| Web | webfold's own CDP server and native engine; the browser tier connects to a CDP endpoint ([BROWSER.md](BROWSER.md)) | `src/cdp/`, `src/acquisition/` |
| Linux desktop | AT-SPI2 accessibility tree first, `/dev/uinput`, X11 and Wayland actions as fallbacks | `src/crates/atspi-perception`, `atspi-perception::uinput`, `atspi-perception::x11`, `atspi-perception::wayland`, `mcp-server` |
| Sandboxed Computers | isolated desktop sessions with live view and fenced human takeover | `src/crates/computer-*` |
| Mobile (Android) | adb and scrcpy, so far against simulated devices only | `src/crates/computer-android`, `computer-mobile::adb`, `computer-mobile::scrcpy`, `mobile-*` |

The desktop lane's contract (observe, act, verify, audit; allowlisted scope; refusals as data) is
described in [desktop/README.md](desktop/README.md) and [desktop/AGENT-RULES.md](desktop/AGENT-RULES.md).
It is not yet exposed through the `webfold-mcp` server's tool list; the faces ship as the
`atspi-kbm-mcp`, `cua-adapter` and `atspi-ego-lite` binaries from `src/crates/mcp-server`.
