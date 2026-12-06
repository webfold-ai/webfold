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


## tapflow, portions used in the desktop and mobile lane (MIT)

Parts of the mobile crates (`src/crates/computer-mobile`, including its `perception` module) are
derived from tapflow (https://github.com/jo-duchan/tapflow, commit
b701b84cf8125c64151d41ee3becb2552b306b73) under the MIT License. The notice and licence text are in
`docs/third-party/tapflow-MIT.txt`.

## Desktop and mobile lane crates (MIT)

The crates under `src/crates/` (formerly the AT-SPI2-cua repository) are MIT-licensed, Copyright (c) 2026
TWN Systems; the licence text is `src/crates/LICENSE-MIT`. The rest of webfold is under the licence in
`LICENSE`.

## drumsd, host-resilience primitives in `computer-session` (Apache-2.0)

These six files are an explicit Apache-2.0 exception inside the otherwise MIT-licensed `src/crates/` tree.

`src/crates/computer-session/src/{admission,journal,gates,lease,retention,idrange}.rs` are adapted from
drumsd (https://github.com/Drums-Labs/drumsd, commit `e7d5078e2409d91b9c6f6eebe97dc26efb1f4e6d`),
specifically `crates/drumsd-core/src/{admission,journal,gates,lease}.rs`, the pure retention logic of
`crates/drumsd-linux/src/forget.rs` and the subuid/subgid pool parse and lowest-free-base pick of
`crates/drumsd-linux/src/idrange.rs`, under the Apache License, Version 2.0 (`LICENSE`).
Copyright 2026 Drums Labs, Inc. The code is reworked, not copied verbatim: renamed for Computers,
made `unsafe`-free (`statvfs` through `rustix`), and extended (quarantine decision, attempt ledger,
persisted leases, an owner-keyed id-range allocator). `crashwatch.rs` and `router.rs` take a design
from drumsd's `crashwatch.rs` and `drums-pool` (process-exit events from the kernel connector; routing to
the owning pool) and no code. No other part of drumsd is used: drums-criu (GPL-2.0) and
`sysinfo.bpf.c` (GPL-2.0-only OR MIT) are neither used nor vendored.
