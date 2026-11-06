# Platform support: Linux (gnu, musl), macOS, Windows

Scope: the root `webfold` package (`Cargo.toml` `[package]`). The desktop-lane crates under
`crates/` and `webfold-exad/` are not covered here.

**Evidence basis.** Nothing in this document has been compiled for macOS, Windows or musl. The
authoring environment cannot fetch the private `Ptyktos/*` git dependencies, so `cargo` cannot
resolve the graph there (`cargo metadata --locked --offline` fails). Every status below comes from
reading the source, `Cargo.toml` and `Cargo.lock`. Grade: `anchor` (structural reading), not
`tested` or `measured`. The first real evidence is the `cross-platform.yml` run.

## 1. Status legend

| Status | Meaning |
|---|---|
| **works (by reading)** | No OS-specific code on this path. Expected to build. Not compiled. |
| **gated off** | Disabled on this target by `cfg`, by a non-default feature, or by a runtime check that returns an error on purpose. |
| **runtime gap** | Compiles, but needs an external program, file or syscall that this OS does not provide by default. |
| **unverified** | Depends on a git dependency or native build step that has not been exercised. |

## 2. Support matrix by target

| Target | Build status | CI coverage | Notes |
|---|---|---|---|
| `x86_64-unknown-linux-gnu` | Primary. The only target with tests. | `ci.yml` (fmt, check, clippy, test, Lean proofs) on `ubuntu-latest`; `cross-platform.yml` native job (check, test compile) | `ci.yml` also runs the full workspace, including the desktop-lane crates. |
| `x86_64-unknown-linux-musl` | Target for the Alpine image. Unverified. | `cross-platform.yml` `musl` job (`cargo check`, lib and bins only); `docker/Dockerfile` (not run in CI) | See section 6 for musl risks. |
| `x86_64-apple-darwin` | Unverified. | `cross-platform.yml` native job (`macos-latest` is arm64, so this target is not run in CI) | |
| `aarch64-apple-darwin` | Unverified. | `cross-platform.yml` native job, `macos-latest` | |
| `x86_64-pc-windows-msvc` | Unverified. | `cross-platform.yml` native job, `windows-latest` | |

Tests are not run on macOS or Windows by any workflow in this repository. Only compilation is
checked there.

## 3. Feature matrix

Columns: Linux (gnu and musl), macOS, Windows. The source reference for each row is in the last
column.

| Feature or binary | Linux | macOS | Windows | Evidence |
|---|---|---|---|---|
| HTML extraction, DOM arena, CSS cascade, Markdown, boilerplate split | works (by reading) | works (by reading) | works (by reading) | `src/html_extract.rs`, `src/dom.rs`, `src/css.rs`, `src/fold.rs`; no `cfg` on target OS, no `libc` |
| Document conversion (PDF, DOCX, XLSX, CSV) via `superdocuments`, `calamine`, `quick-xml` | unverified | unverified | unverified | `Cargo.toml` git deps `superdocuments`, `calamine` |
| `flaresolverr` binary: `POST /v1`, `GET /health`, optional `/metrics` | works (by reading) | works (by reading) | works (by reading) | `src/bin/flaresolverr.rs`, `main`; `src/router.rs`, `serve` binds whatever `HOST:PORT` says |
| `webfold-mcp` (stdio JSON-RPC) | works (by reading) | works (by reading) | works (by reading) | `src/bin/webfold_mcp.rs`, `main` reads stdin; no listener |
| `webfold-mcp` test helper `sleep` | runtime gap in tests only | works | runtime gap in tests only | `src/bin/webfold_mcp/tests.rs:65` runs `sleep` |
| `webfold headless serve` (CDP WebSocket) | works (by reading) | works (by reading) | works (by reading) | `src/main.rs`, `"serve"` under `headless`; `format!("127.0.0.1:{port}")` (loopback only) |
| `webfold proxy` | works (by reading) | works (by reading) | works (by reading) | `src/main.rs`, `"proxy"`; loopback only |
| curl-backed fetch paths (`--proxy` navigation, sitemap, `document`, GitHub fetch) | runtime gap if no `curl` | works (ships `curl`) | works on Windows 10 1803+ (ships `curl.exe`); older Windows: runtime gap | `src/fetch.rs:1511`, `src/headless.rs:991`, `src/sitemap.rs:92`, `src/cli/document.rs:30,88`, `src/scanner/ghfetch.rs:14` |
| WARC `.gz` and replay read via `gunzip` | works (gzip installed) | works (gzip installed) | runtime gap unless a `gunzip` is on PATH | `src/cli/warc.rs:14,131`, `src/cli/replay.rs:131,165` |
| Cookie import, Chrome v10/v11 (`cookie_import`) | runtime gap: needs `secret-tool` and a Secret Service | runtime gap: needs `security` and Keychain access (prompts) | **gated off**: returns an error by design | `src/cookie_import/chrome.rs` `import_chrome_cookies_for_platform` (`cfg!(target_os)` dispatch, `bail!` on other OS) |
| Raw SYN scan (`scan-raw` feature, not default) | works by reading, needs `CAP_NET_RAW` | works by reading, needs root | **gated off**: all raw code is `cfg(all(feature = "scan-raw", unix))` | `src/scan/mod.rs:315-450`, `Cargo.toml` `scan-raw` |
| Landlock sandbox (`sandbox` feature, not default) | Linux only | **gated off** by feature (do not enable) | **gated off** by feature (do not enable) | `src/lib.rs:105`, `src/sandbox/mod.rs:44` (`cfg(feature="sandbox")`, no target gate); `landlock` is Linux-only |
| Browser profile (`--profile`, `src/profile.rs`) | works | works; `restrict` applies unix mode | works; permission calls are no-ops (`src/profile.rs:265,273`) | `src/profile.rs:260-275` |
| Profile sealing with `WEBFOLD_PROFILE_SEED` (`secrets` feature) | works | runtime gap: reads `/dev/urandom` | runtime gap: reads `/dev/urandom` | `src/profile.rs:205` (the read is not `cfg`-gated; macOS has `/dev/urandom`, Windows does not) |
| Secrets and TOTP (`secrets` default feature: `kleis`, `hashtrinity` totp) | unverified | unverified | unverified | `Cargo.toml` `kleis` and `hashtrinity_totp` git deps |
| Parquet and Iceberg sink (`src/sink`, default feature `native`) | unverified | unverified | unverified | `Cargo.toml` `parquet`, `iceberg`, `arrow-*` |
| Bundled fonts for render (`bundled-fonts`) | works | works | works | `assets/fonts/*.ttf` via `include_bytes!`; the renderer never reads host fonts |
| SQLite cookie store (`rusqlite` bundled) | works (needs a C compiler) | works (needs a C compiler) | unverified (MSVC C build of SQLite) | `Cargo.toml` `rusqlite` bundled |
| DNS resolver used by webfold itself | works (reads `/etc/resolv.conf`) | works (reads `/etc/resolv.conf`) | falls back to `1.1.1.1:53` | `src/dns.rs:171-183` (`#[cfg(unix)]` read of `/etc/resolv.conf`, else fixed fallback) |
| Desktop lane (`crates/computer-*`, `atspi`, `evdev`, `uinput`, `zbus`, `wayland-*`) | Linux only, out of scope | not supported | not supported | Excluded from `cross-platform.yml` by `-p webfold` |
| `examples/seedbench.rs` | works | **does not build**: uses `posix_fadvise`, which macOS does not provide | **does not build**: uses `std::os::unix` | `examples/seedbench.rs:1382,1396-1408`; not fixed (outside `src/`) |
| `/proc` readers (RSS) | works | returns 0 (runtime) | returns 0 (runtime) | `src/cli/warc.rs:396`, `src/bin/dev_search_bench.rs:70` |
| `/tmp` and `HOME` fallbacks for caches | works | works | runtime gap: the code reads `HOME` only (never `USERPROFILE`), so the cache dir is `None` unless `XDG_CACHE_HOME` is set | `src/folder.rs:440-443`, `src/cli/gain.rs:85`, `src/bin/webfold_mcp.rs:2678` |

## 4. Native build requirements

All targets need:
- Rust 1.97.0. `rust-toolchain.toml` pins it with `rustfmt` and `clippy`. Install `rustup`; cargo
  installs the pinned toolchain on first use.
- Git, with credentials for the private git dependencies. Cargo fetches them with the git CLI
  (`CARGO_NET_GIT_FETCH_WITH_CLI=true`). The workflows rewrite `https://github.com/` and the
  gitlab mirror URL to an authenticated GitHub URL. This is the same rewrite as `ci.yml`, and it uses
  the same secret, `CARGO_SUBSTRATE_TOKEN`. Locally, use an equivalent `git config --global url.<...>.insteadOf`.
- A C compiler (`cc` crate): `ring` 0.17.14, `zstd-sys` 2.1.0 (bundled), `libsqlite3-sys` 0.38.2
  (bundled), `aws-lc-sys` 0.45.0.
- CMake. `aws-lc-sys` is pulled in by `rustls` through `aws-lc-rs` (see `Cargo.lock`), and its build
  script uses the `cmake` crate 0.1.58.

macOS (x86_64 and aarch64):
- Xcode Command Line Tools (`xcode-select --install`).
- `brew install cmake`.
- Nothing else. `rustls-native-certs` uses the system Security framework at runtime.

Windows x86_64 (`x86_64-pc-windows-msvc`):
- Visual Studio 2022 Build Tools with the "Desktop development with C++" workload (MSVC and the
  Windows SDK). Build from an "x64 Native Tools" prompt, or rely on rustup's linker discovery.
- CMake on `PATH`.
- NASM on `PATH`. This is the documented requirement of `aws-lc-sys` for x86_64 Windows assembly.
  This was not checked here; `cross-platform.yml` installs it with Chocolatey.
- Git for Windows. Enable long paths: `git config --system core.longpaths true`.

musl (`x86_64-unknown-linux-musl`):
- Debian or Ubuntu: `apt-get install musl-tools cmake perl pkg-config`, then
  `rustup target add x86_64-unknown-linux-musl`. On a glibc host, set
  `CC_x86_64_unknown_linux_musl=musl-gcc` and `AR_x86_64_unknown_linux_musl=ar`.
- Alpine: `apk add build-base musl-dev cmake perl git pkgconf`. The native toolchain is then the musl toolchain.

## 5. Build and check commands

Check and test compilation (what the CI runs):

```sh
cargo check --locked -p webfold --lib --bins
cargo test  --locked -p webfold --lib --bins --tests --no-run
```

Release binaries:

```sh
# Linux gnu, macOS and Windows (PowerShell: use the same line)
cargo build --release --locked -p webfold \
  --bin webfold --bin flaresolverr --bin webfold-mcp --bin webfold-scanner

# Linux musl
rustup target add x86_64-unknown-linux-musl
cargo build --release --locked -p webfold --target x86_64-unknown-linux-musl \
  --bin flaresolverr --bin webfold

# macOS, explicit target (the default is the host triple)
cargo build --release --locked -p webfold --target x86_64-apple-darwin --bin webfold
cargo build --release --locked -p webfold --target aarch64-apple-darwin --bin webfold
```

Binaries are `webfold` and `webfold.exe`, and `flaresolverr`, `webfold-mcp`, `webfold-scanner` (and
`.exe` on Windows). Default features are `native`, `bundled-fonts`, `osint`, `view`, `secrets`.
`scan-raw`, `sandbox` and `residential-proxy` are off.

Do not use `--all-targets` on macOS or Windows. It builds `examples/seedbench.rs`, which does not
compile there (section 3).

## 6. musl and Alpine risks in the dependency closure

Checked by reading `Cargo.lock` and grepping `src/`:

- **No `openssl-sys`, `libz-sys`, `libloading` or `dlopen`** in the lock file. There is no OpenSSL
  link and no runtime library loading.
- **No glibc-only symbols** in `src/`: a grep for `gnu_get_libc_version`, `__errno_location`,
  `getauxval`, `backtrace_symbols`, `malloc_trim`, `mallinfo`, `pthread_getattr_np`, `memfd_create`,
  `statx`, `epoll`, `eventfd`, `signalfd` and `pidfd` found nothing.
- **`aws-lc-sys` 0.45.0** (C, built with CMake through `aws-lc-rs`, reached from `rustls`). Upstream
  supports musl. Not built here. Watch the first musl check for CMake or compiler errors.
- **`ring` 0.17.14**. Upstream supports musl. Uses `cc` and assembly. Not built here.
- **`zstd-sys` 2.1.0 and `libsqlite3-sys` 0.38.2, both bundled C.** Compile with the musl C toolchain.
  Not built here.
- **DNS.** `src/dns.rs` sends UDP to the nameserver from `/etc/resolv.conf`. HTTP clients resolve
  through `getaddrinfo`, which on musl behaves differently from glibc for `search`, `ndots`, `options`
  and parallel A/AAAA queries. Test lookups inside the target network before relying on crawls.
- **Time zones.** `chrono` local time uses the system TZDB. The Alpine image installs `tzdata`.
- **TLS roots.** `rustls-native-certs` reads `/etc/ssl/certs`. The Alpine image installs `ca-certificates`.
- **Thread stacks.** Rust's `std` sets its own default stack size for spawned threads, so musl's
  smaller pthread default is not expected to matter. Not measured.
- **Sandbox.** Landlock is Linux-only and off by default. It is not musl-specific.

## 7. Source changes made for this work

Audit method: grep `src/` (and `build.rs`, `examples/`, `tests/`, `view-bench/`) for `std::os::unix`,
`os::windows`, `libc::`, `/proc`, `/dev`, `/etc`, `/usr`, `/tmp`, `signal`, `AsRawFd`, `PermissionsExt`,
`symlink`, `Command::new` and `cfg(target_os)`, then read each hit for its `cfg` context.

Only one change in `src/` was needed:

| File | Lines | Change | Reason |
|---|---|---|---|
| `src/cookie_import/tests.rs` | 231 | `#[cfg(unix)]` on `use std::{ffi::OsString, path::PathBuf};` | Used only by the shell-script helper below. |
| `src/cookie_import/tests.rs` | 286 | `#[cfg(unix)]` on `fn fake_secret_tool` | It calls `std::os::unix::fs::PermissionsExt` unconditionally. `std::os::unix` does not exist on Windows, so `cargo test --no-run` fails to compile on Windows. |
| `src/cookie_import/tests.rs` | 328 | `#[cfg(unix)]` on `linux_v11_fixture_decrypts_with_the_keyring_password_from_secret_tool` | Calls `fake_secret_tool`. |
| `src/cookie_import/tests.rs` | 360 | `#[cfg(unix)]` on `secret_tool_without_the_entry_is_a_clear_error` | Calls `fake_secret_tool`. |

Linux behaviour is unchanged: `cfg(unix)` is true there and all four items compile as before.
`rustfmt --check` passes on the edited file. The change has not been compiled.

Hits that were already correctly gated, so no change was made:
- `src/headless.rs:1093-1096` (`DirBuilderExt`, `cfg(unix)`), `1661`, `1710` (tests).
- `src/folder.rs:623-624` (`cfg(unix)` symlink in a test).
- `src/dns.rs:171` (`cfg(unix)`).
- `src/profile.rs:260-275` (`cfg(unix)` and `cfg(not(unix))` pairs).
- `src/dataset/search/tests.rs:186-189` (`mod cli` is `cfg(unix)`).
- `src/scan/mod.rs:315-450` (every `libc` call is `cfg(all(feature = "scan-raw", unix))`).

Hits that were **not** changed, and why:
- `examples/seedbench.rs:1382,1396-1408`: `std::os::unix::io::AsRawFd`, `std::os::unix::fs::FileExt`,
  and `posix_fadvise` via `extern "C"`. This would not build on macOS (no `posix_fadvise`) or
  Windows (no `std::os::unix`). It is outside the allowed scope (`src/` only). The orchestrator
  should decide: gate the example with `#![cfg(unix)]`-style code, or delete it from the cross-platform
  path. `cross-platform.yml` avoids it with `--lib --bins --tests`.
- `src/sandbox/mod.rs` and `src/lib.rs:105`: the module is gated only by the `sandbox` feature. It
  is off by default. Gating it on `target_os = "linux"` in `src/lib.rs` would be the right fix, but
  it is not needed for the default build and was not made here. The `landlock` dependency
  is in `[dependencies]` as optional, so enabling `sandbox` on macOS or Windows is a build risk.
- `src/cli/warc.rs:396`, `src/bin/dev_search_bench.rs:70`: runtime `/proc` reads. They compile everywhere.
- `src/profile.rs:205`: runtime `/dev/urandom` read in sealing. Compiles everywhere. Failing at runtime on Windows.
  A fix needs a behaviour change (a different entropy source), which is outside this task.

`build.rs` uses only `git` and file reads, with no unix-only code.

## 8. Known runtime gaps (not build failures)

1. Windows: `gunzip` shell-out for WARC `.gz` (`src/cli/warc.rs:14`, `src/cli/replay.rs:131,165`).
2. Windows: the cache and data fallbacks read `HOME` only (`src/folder.rs:443`, `src/cli/gain.rs:85`,
   `src/osint/faces.rs:237`). Set `XDG_CACHE_HOME`, `XDG_DATA_HOME` or `WEBFOLD_HOME`. `USERPROFILE` is not read.
3. Windows: cookie import is intentionally refused (`src/cookie_import/chrome.rs`).
4. macOS and Windows: sealed profiles read `/dev/urandom` (`src/profile.rs:205`). Windows fails.
5. `scan-raw` requires root or `CAP_NET_RAW`, and is off by default.
6. Any platform: the CDP and proxy servers bind `127.0.0.1` only. A container or a cross-host
   deployment needs a code change to bind other addresses, so these are not offered as network
   services in `deploy/k8s/`.

## 9. Open questions for the orchestrator

- **Licence conflict.** The root `Cargo.toml` says `license-file = "LICENSE"` with a comment naming
  FSL-1.1-ALv2 and `[workspace.package] license = "MIT"`. This work uses `Apache-2.0` everywhere, as
  instructed (`docker/Dockerfile` labels, `packaging/` manifests). Which licence is correct needs a decision.
- **Duplicate hashtrinity.** `Cargo.lock` has two `hashtrinity` packages (rev `2c36b99…` and rev
  `71af824…`). `build.rs` counts them and will print `FAIL — 2 hashtrinity SourceIds` in `webfold doctor`.
  This predates this work. It is not a build error, but it contradicts the invariant the comment
  describes.
- **`examples/seedbench.rs`** (section 7). Decide how to gate or remove it.
- **Private dependencies in packaging.** The Homebrew formula and winget manifests in `packaging/`
  are templates. A public build needs the Ptyktos git dependencies to be public, or vendored.
