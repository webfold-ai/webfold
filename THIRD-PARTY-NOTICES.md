# Third-party notices

## Liberation Fonts (bundled, subset)

`assets/fonts/webfold-*.ttf` are subsets of Liberation Fonts 2.1.5.

- Copyright (c) 2010 Google Corporation with Reserved Font Names Arimo, Tinos and Cousine.
- Copyright (c) 2012 Red Hat, Inc. with Reserved Font Name Liberation.
- License: SIL Open Font License, Version 1.1. Full text: `assets/fonts/OFL.txt`; how the
  subsets were made: `assets/fonts/README.md`.

The fonts are embedded in the binary behind the `bundled-fonts` cargo feature (default on);
build with `--no-default-features` (or without that feature) to exclude them. The Font Software
is not sold by itself; the OFL conditions (license text accompanies the fonts, no use of the
Reserved Font Names by the Modified Version, derivative remains under the OFL) are met by the
files and notices above.


## Moli — EventSource stream decoder (lifted source)

`src/cdp/live/eventsource.rs` is Moli's `EventSourceParser`
(`moli-renderer-v8/src/network_host/event_source/parser.rs`), lifted with only its module path and
visibility changed. Moli is dual-licensed Apache-2.0 OR MIT (`LICENSE-APACHE`, `LICENSE-MIT`);
Copyright (c) 2026 Moli contributors. It decodes the Server-Sent Events stream (BOM, CR/LF/CRLF line ends,
`data`/`event`/`id`/`retry` fields, blank-line dispatch) for the page's `EventSource`.

The drumsd-derived files, the tapflow portions and the MIT-licensed desktop-lane crates moved with the computer-use
crates to webfold-ai/webfold-saas-api (crates/computer/, Orca item 267); their attribution moved with them.
