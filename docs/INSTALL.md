# Installing webfold

## Status of this page

- GitHub release `v0.1.0` (2026-09-17) exists with two tarballs (`x86_64` gnu and musl) and **no
  `SHA256SUMS`**. `v0.2.0` is published with `SHA256SUMS`, one tarball (`x86_64` gnu), a `.deb` and a `.rpm`
  (the last two built on the build box, see the matrix). No aarch64 or musl tarball, apt or rpm repository, AUR
  package or install script has been published.
- Release tarballs are named `webfold-<tag>-<target>.tar.gz` (for example
  `webfold-v0.2.0-x86_64-unknown-linux-gnu.tar.gz`). The sections below that show `webfold-${TARGET}.tar.gz` under
  `https://webfold.ai/download/latest/` describe a hosting layout that is **not live**.
- The intended way to install a release is `webfold-wizard`, now the workspace member `crates/webfold-wizard` in this repository. It
  installs only a release that carries `SHA256SUMS` and whose archive matches it, so `v0.1.0` cannot be installed
  with it. See [Install with webfold-wizard](#install-with-webfold-wizard).
- The `v0.2.0` binaries were built on the build box (Ubuntu 24.04, glibc 2.39) with the recipe in
  `.github/workflows/package-release.yml`, not by GitHub Actions: Actions is billing-blocked. They need glibc 2.39
  or newer.
- The repository is public (`github.com/webfold-ai/webfold`); nothing below needs GitHub credentials.
- The build depends on git dependencies pinned in `Cargo.toml` under `github.com/webfold-ai/*` (transcode, ruler,
  superdocuments, calamine, apeiron, wirefold, transport, and `iotadb-bm25` and `kleis` from `webfold-ai/iotadb`).
  Every method below that builds from source fetches them over HTTPS with the git CLI.
- The packaging recipes in `deploy/packaging/` were written but not run. The status of each method is stated below.

Status labels used on this page:

- **works today**: run and checked in this repository.
- **needs first release**: depends on a release artefact or download URL that does not exist yet.
- **not run**: the recipe is written, but has not been run end to end.

Only the checks named in the matrix were run. Building from source works on the build box (the `v0.2.0` build
completed in 4 m 55 s there); it has not been run in the authoring sandbox.

## Install matrix

| Method | Status | Section |
|---|---|---|
| `webfold-wizard install` | **verified** on 2026-11-22 against the real `v0.2.0` tarball and `SHA256SUMS` (`webfold-wizard` PR #2 at d472217, `--from-dir`, throwaway `HOME`): installed 4 binaries, `webfold --version` = `v0.2.0`, PATH block written, Claude and Codex registered, a dead entry pruned, a second run changed nothing, and `webfold-mcp` answered an MCP `initialize` as 0.2.0. Not yet run through `gh` against the published release (the release is now published; that download path has not been re-run). | [Install with webfold-wizard](#install-with-webfold-wizard) |
| Install script (`curl`) | needs first release (the script is not in this repository) | [Install script](#install-script) |
| Prebuilt tarball, x86_64 gnu | **verified** on 2026-11-23 for `v0.2.0`: downloaded from the GitHub release, `sha256sum -c` OK, extracted, `webfold --version` = `v0.2.0`, dynamically linked against glibc. Not run on a clean host. | [Prebuilt tarball](#prebuilt-tarball) |
| Prebuilt tarball, aarch64 gnu | not built (no aarch64 cross linker on the build box) | [Prebuilt tarball](#prebuilt-tarball) |
| Prebuilt tarball, x86_64 musl | not built: the build box has no musl C compiler (`x86_64-linux-musl-gcc`), and installing one needs root | [Prebuilt tarball](#prebuilt-tarball) |
| Debian / Ubuntu `.deb` (prebuilt) | **built and inspected, not installed** for `v0.2.0-1` (amd64): downloaded from the GitHub release, `sha256sum -c` OK, `dpkg-deb -I` and `-c` list the four binaries, the man page and the MCP units, `Depends: libc6 (>= 2.39)`; the extracted `usr/bin/webfold --version` = `v0.2.0`. The control file still has a placeholder Maintainer (`TODO(owner)`). | [Debian and Ubuntu](#debian-and-ubuntu) |
| Debian / Ubuntu `.deb` (build with cargo-deb) | not run | [Debian and Ubuntu](#debian-and-ubuntu) |
| Fedora / RHEL `.rpm` (prebuilt) | **built, not inspected, not installed** for `v0.2.0-1` (x86_64): downloaded from the GitHub release, `sha256sum -c` OK. No `rpm` tooling on the build box or the workstation, so the contents were not listed. | [Fedora and RHEL](#fedora-and-rhel) |
| Fedora / RHEL `.rpm` (build with rpmbuild or cargo-generate-rpm) | not run; needs vendored sources | [Fedora and RHEL](#fedora-and-rhel) |
| Arch Linux (`PKGBUILD-bin`, prebuilt) | needs first release | [Arch Linux](#arch-linux) |
| Arch Linux (`PKGBUILD`, from source) | not run; needs tag `v0.1.0` | [Arch Linux](#arch-linux) |
| Nix flake | not run; x86_64-linux only | [Nix](#nix) |
| `cargo install --git` | not run | [cargo install](#cargo-install---git) |
| `git clone` + `cargo build --release` | built on Linux x86_64 (2026-12-08) | [Build from a checkout](#build-from-a-checkout) |

## Install with webfold-wizard

Status: **verified** from a downloaded release directory (see the matrix for exactly what was run); the `gh` download path waits for the release to be published. It refuses any release without `SHA256SUMS`. The crate is `crates/webfold-wizard` in this repository; its [README](../crates/webfold-wizard/README.md) has the full reference.

Build it from a checkout of this repository:

```sh
cargo build -p webfold-wizard --release
```

Then install and register the local MCP server:

```sh
webfold-wizard install     # latest stable semver; downloads with gh, verifies SHA256SUMS, installs to ~/.local/bin
webfold-wizard path        # put ~/.local/bin on PATH for new shells
webfold-wizard register    # register webfold-mcp with Claude Code, Codex, Cursor and opencode
webfold-wizard doctor      # fails if a second webfold shadows the install, a registration points elsewhere, or a dead entry exists
```

`webfold-wizard install --from-dir DIR --version vX.Y.Z` installs from a release already downloaded into `DIR`
(the tarball and `SHA256SUMS`), with the same checksum rule. After installing, `webfold --version` must equal the
tag or the install fails and the previous binaries are kept as `*.prev`.

This is the **self-hosted** path: the MCP server is a local process started over stdio. A **hosted** deployment serves MCP remotely and needs an endpoint URL and credentials instead; the wizard does not write a remote entry or manage a token, so that registration is done with the client directly.

## Install script

Status: **needs first release**. The install script is built in the website repository, not here. Its URL is not
confirmed in this repository and is not live. Use the prebuilt tarball until it is.

```sh
# <install-script-url>: TBD by the website repository. Not live.
curl -fsSL <install-script-url> | sh
```

## Prebuilt tarball

Status: **verified** for `x86_64-unknown-linux-gnu` at `v0.2.0` (see the matrix). The GitHub release asset is `webfold-v0.2.0-x86_64-unknown-linux-gnu.tar.gz`; the `webfold.ai` URLs below are not live. No aarch64 or musl tarball exists for `v0.2.0`.

```sh
ARCH=x86_64   # or aarch64
TARGET="${ARCH}-unknown-linux-gnu"
curl -fLO "https://webfold.ai/download/latest/webfold-${TARGET}.tar.gz"   # not live until the first release
curl -fLO "https://webfold.ai/download/latest/SHA256SUMS"                  # not live until the first release
sha256sum -c SHA256SUMS --ignore-missing
tar -xzf "webfold-${TARGET}.tar.gz"
sudo install -m 0755 "webfold-${TARGET}/webfold" \
  "webfold-${TARGET}/webfold-mcp" \
  "webfold-${TARGET}/flaresolverr" \
  "webfold-${TARGET}/webfold-scanner" /usr/local/bin/
sudo install -m 0644 "webfold-${TARGET}/webfold.1" /usr/local/share/man/man1/webfold.1
webfold --version
```

The tarball holds the four binaries, `webfold.1`, the systemd units `webfold-mcp@.service` and
`webfold-mcp.socket` (not installed by this recipe, see [MCP socket](#mcp-socket)), `LICENSE`, `NOTICE`,
`THIRD-PARTY-NOTICES.md` and `README.md`.

**Verify the checksum** before installing: `sha256sum -c SHA256SUMS --ignore-missing` must print `OK` for the
tarball you downloaded. `SHA256SUMS` is not signed; no signing key exists yet.

**Upgrade:** repeat the steps above; `install` overwrites the binaries.

**Uninstall:**

```sh
sudo rm -f /usr/local/bin/webfold /usr/local/bin/webfold-mcp /usr/local/bin/flaresolverr /usr/local/bin/webfold-scanner
sudo rm -f /usr/local/share/man/man1/webfold.1
```

## Debian and Ubuntu

### Prebuilt `.deb`

Status: **built and inspected, not installed** for `v0.2.0-1` (amd64). The GitHub release asset is `webfold_0.2.0-1_amd64.deb`; the `webfold.ai` URL below is not live and its file name is proposed. There is no apt repository. Install the downloaded file directly.

```sh
ARCH="$(dpkg --print-architecture)"
curl -fLO "https://webfold.ai/download/latest/webfold_0.2.0-1_${ARCH}.deb"   # not live; file name is proposed
curl -fLO "https://webfold.ai/download/latest/SHA256SUMS"                     # not live
sha256sum -c SHA256SUMS --ignore-missing
sudo apt install "./webfold_0.2.0-1_${ARCH}.deb"
webfold --version
```

`apt install ./file.deb` pulls in `curl` and `gzip` (Recommends). The package installs `/usr/bin/webfold`,
`webfold-mcp`, `flaresolverr` and `webfold-scanner`, a man page, documentation, and the disabled MCP socket and
service units.

**Uninstall:** `sudo apt remove webfold`. **Upgrade:** `sudo apt install ./webfold_<new>_<arch>.deb`.

### Build a `.deb` from source with cargo-deb

Status: **not run**.
`cargo-deb` reads `[package.metadata.deb]` in `Cargo.toml`.

```sh
sudo apt install -y build-essential cmake pkg-config git curl ca-certificates
# Rust 1.97.0 from rust-toolchain.toml: install rustup from https://rustup.rs, not the apt rustc.
export CARGO_NET_GIT_FETCH_WITH_CLI=true
cargo install cargo-deb --locked
git clone https://github.com/webfold-ai/webfold.git
cd webfold
cargo build --release --locked --bin webfold --bin webfold-mcp --bin flaresolverr --bin webfold-scanner
cargo deb --no-build
sudo apt install ./target/debian/webfold_*.deb
```

### Build a `.deb` with debhelper (`deploy/packaging/debian/`)

Status: **not run**. The debhelper layout is in `deploy/packaging/debian/`. It must sit at the root of a source tree
as `debian/`. Its `rules` file runs `cargo build --locked` and does not vendor the git dependencies, so an
archive-style build without network access will fail until vendored sources are added.

```sh
sudo apt install -y debhelper devscripts build-essential cmake pkg-config git
cp -r deploy/packaging/debian ./debian          # from the repository root
chmod +x debian/rules
dpkg-buildpackage -us -uc -b
sudo apt install ../webfold_0.1.0-1_*.deb
```

## Fedora and RHEL

### Prebuilt `.rpm`

Status: **built, not inspected, not installed** for `v0.2.0-1` (x86_64). The GitHub release asset is `webfold-0.2.0-1.x86_64.rpm`; the `webfold.ai` URL below is not live and its file name is proposed.

```sh
ARCH="$(uname -m)"
curl -fLO "https://webfold.ai/download/latest/webfold-0.2.0-1.${ARCH}.rpm"   # not live; file name is proposed
curl -fLO "https://webfold.ai/download/latest/SHA256SUMS"                    # not live
sha256sum -c SHA256SUMS --ignore-missing
sudo dnf install "./webfold-0.2.0-1.${ARCH}.rpm"
webfold --version
```

**Uninstall:** `sudo dnf remove webfold`. **Upgrade:** `sudo dnf upgrade ./webfold-<new>.rpm`.

### Build an `.rpm` with rpmbuild

Status: **not run**. `deploy/packaging/rpm/webfold.spec` needs two sources: the tagged source tarball (Source0) and a
vendored-dependency tarball (Source1). Source1 is not produced by any script in this repository yet. Create it
with `cargo vendor --locked` (see the comment at the top of the spec).

```sh
sudo dnf install -y rpm-build cargo rust gcc gcc-c++ make cmake pkgconf-pkg-config
rpmdev-setuptree                          # from rpmdevtools
cp deploy/packaging/rpm/webfold.spec ~/rpmbuild/SPECS/
# Put webfold-0.1.0.tar.gz and webfold-0.1.0-vendor.tar.xz into ~/rpmbuild/SOURCES/
rpmbuild -ba ~/rpmbuild/SPECS/webfold.spec
```

### Build an `.rpm` with cargo-generate-rpm

Status: **not run**. It reads `[package.metadata.generate-rpm]`.

```sh
cargo install cargo-generate-rpm --locked
cargo build --release --locked --bin webfold --bin webfold-mcp --bin flaresolverr --bin webfold-scanner
cargo generate-rpm
sudo dnf install target/generate-rpm/webfold-*.rpm
```

## Arch Linux

### Prebuilt (`PKGBUILD-bin`)

Status: **needs first release**. The PKGBUILD names version `0.1.0` and `.../download/latest/` URLs. When the
latest release changes, the PKGBUILD must be updated to match. That is an open question (see below).

```sh
mkdir -p ~/build/webfold-bin
cp deploy/packaging/arch/PKGBUILD-bin ~/build/webfold-bin/PKGBUILD
cd ~/build/webfold-bin
makepkg -si
```

`makepkg` checks the tarball against `SHA256SUMS` in `prepare()`. `pacman -Qi webfold-bin` shows what was installed.
**Uninstall:** `sudo pacman -Rns webfold-bin`.

### From source (`PKGBUILD`)

Status: **not run**. `pkgver` is `0.1.0` (tag `v0.1.0` exists; the release being published is `v0.2.0`, so bump `pkgver` once that tag exists). The
source archive is the tagged tarball on GitHub.

```sh
mkdir -p ~/build/webfold
cp deploy/packaging/arch/PKGBUILD ~/build/webfold/PKGBUILD
cd ~/build/webfold
makepkg -si
```

`deploy/packaging/arch/.SRCINFO` and `.SRCINFO-bin` were written by hand, not by `makepkg --printsrcinfo`. Regenerate them
with `makepkg --printsrcinfo > .SRCINFO` before publishing.

## Nix

Status: **not run**. `flake.nix` builds on `x86_64-linux` only. It pins these inputs: the Crane pipeline
library (`Tasmanian-Cloud/hosting-runtime`, private) and the `Webfold/*` git inputs. The repository's Nix notes are in
`docs/NIX.md`; the desktop-lane crates and their flake moved to `webfold-saas-api` (`crates/computer/`) in item 267.

Access: `nix` fetches `git+https` URLs with your git credentials. Use an SSH-capable or token-backed setup for
`github.com`, for example `gh auth setup-git`.

```sh
# Build the CLI from the repository:
nix build 'git+https://github.com/webfold-ai/webfold#webfold'
./result/bin/webfold --version

# Install into your profile:
nix profile install 'git+https://github.com/webfold-ai/webfold#webfold'

# Run without installing (not run: relies on the package's main program):
nix run 'git+https://github.com/webfold-ai/webfold#webfold' -- --version

# Development shell (flake exposes devShells.default):
nix develop 'git+https://github.com/webfold-ai/webfold'
```

Other flake outputs: `webfold-mcp`, `flaresolverr`, `webfold-scanner`, `webfold-sbom`, `webfold-mcp-oci-layout`.
For a local checkout, `git add` new files before `nix build .#...`, because Nix only sees tracked files.

**Uninstall:** `nix profile list` to find the name, then `nix profile remove <name>`.

## cargo install --git

Status: **not run**. `--bin` limits the install to
the four shipped binaries; without it, `cargo install` also installs the development binaries.

```sh
sudo apt install -y build-essential cmake pkg-config git   # or the equivalents in the table below
export CARGO_NET_GIT_FETCH_WITH_CLI=true
cargo install --git https://github.com/webfold-ai/webfold --locked webfold \
  --bin webfold --bin webfold-mcp --bin flaresolverr --bin webfold-scanner
```

**Uninstall:** `cargo uninstall webfold`.

## Build from a checkout

Status: **built on Linux x86_64** (2026-12-08, Rust 1.97.0): `cargo build --release` finished in 12 minutes on a shared 8-core build machine (4 parallel jobs) from a clean checkout and left `Cargo.lock` unchanged; the quick-start commands ran. Other platforms are listed in [PLATFORMS.md](PLATFORMS.md).

```sh
git clone https://github.com/webfold-ai/webfold.git
cd webfold
export CARGO_NET_GIT_FETCH_WITH_CLI=true
cargo build --release --locked --bin webfold --bin webfold-mcp --bin flaresolverr --bin webfold-scanner
./target/release/webfold --version
```

`--locked` makes Cargo use `Cargo.lock` exactly. Use `cargo build --release` without `--bin` to build every binary
target, including the development binaries `bench`, `dev-search-bench` and the `view_*` tools, and the
`webfold-wizard` installer from `crates/webfold-wizard` (`cargo build -p webfold-wizard --release` builds it alone).

### Native requirements

Rust **1.97.0** is pinned in `rust-toolchain.toml`. Install it with rustup. The Nix build pins 1.99.0 instead.
`Cargo.toml` `rust-version = "1.87"` applies only to the desktop-lane crates.

Found by reading `Cargo.lock` (the root package's dependency closure) and `build.rs`:

| Requirement | Why | Packages |
|---|---|---|
| C compiler (gcc or clang) and `make` | `ring`, `libsqlite3-sys` (bundled SQLite), `zstd-sys`, `aws-lc-sys` build C | Debian: `build-essential`; Fedora: `gcc gcc-c++ make`; Arch: `base-devel` (or `gcc`); macOS: Xcode CLT |
| `cmake` | `aws-lc-sys` (reached through `rustls-webpki` and `aws-lc-rs`) | Debian: `cmake`; Fedora: `cmake`; Arch: `cmake` |
| `pkg-config` | probed by the `-sys` crates | Debian: `pkg-config` (or `pkgconf`); Fedora: `pkgconf-pkg-config`; Arch: `pkgconf` |
| `git` | Cargo fetches the git dependencies with the git CLI (`CARGO_NET_GIT_FETCH_WITH_CLI=true`). `build.rs` also calls `git rev-parse` and falls back when it fails. | any |
| Network access to `github.com/webfold-ai/*` | git dependencies in `Cargo.toml` and `Cargo.lock` | credentials needed |

Not required: OpenSSL (TLS is `rustls`), libdbus, ALSA, Wayland, libclang (no `bindgen` in the closure).

Runtime tools that webfold calls, found in `src/`:

| Tool | Used by | Needed for |
|---|---|---|
| `curl` | `src/headless.rs` and the proxy path | HTTP paths that shell out; the tests that exercise them block without it |
| `gunzip` (`gzip`) | `src/cli/warc.rs`, `src/cli/replay.rs` | WARC and replay commands |
| `secret-tool` (`libsecret-tools`) | `src/cookie_import/keyring.rs` | Chrome cookie import on Linux only |
| A Chromium-compatible browser | none launched by webfold; it connects to a CDP endpoint | browser features only |

Tesseract and Poppler: webfold's own source has no reference to either. OCR goes through the external
`superdocuments` git dependency (`src/cli/document.rs`), which could not be read here. Treat "Tesseract and
Poppler are needed only for OCR" as **unconfirmed**. Neither is listed above.

Native package list, one line per distribution:

```sh
# Debian / Ubuntu
sudo apt install -y build-essential cmake pkg-config git curl ca-certificates
# Fedora / RHEL
sudo dnf install -y gcc gcc-c++ make cmake pkgconf-pkg-config git curl
# Arch
sudo pacman -S --needed base-devel cmake pkgconf git curl
```

## Checksums

Every release will ship `SHA256SUMS` next to its files. Download it and check the files you downloaded:

```sh
sha256sum -c SHA256SUMS --ignore-missing
```

Each line must print `OK`. There is no signature yet. The checksum proves the file matches the one listed in
`SHA256SUMS`, not who produced it. Signing is an open question.

## MCP socket

`webfold-mcp` speaks JSON-RPC on stdin and stdout. It cannot listen on a port. The packages ship a socket-activated
unit, which is **not enabled by default**:

- `webfold-mcp.socket` listens on `/run/webfold-mcp.sock` (mode 0600, root only).
- `webfold-mcp@.service` starts one `webfold-mcp` per connection, as a `DynamicUser`, with the hardening in the
  unit file.

To enable it on a systemd host, once you have decided who may connect:

```sh
sudo systemctl enable --now webfold-mcp.socket
```

Status: **not run** (not started on a systemd host).

## Known gaps

- Two published releases: `v0.1.0` (no `SHA256SUMS`, so `webfold-wizard` refuses it) and `v0.2.0` (with `SHA256SUMS`). No signing key, no install-script URL, no aarch64 or musl tarball for `v0.2.0`.
- The `.deb` control file has a placeholder Maintainer (`TODO(owner)`); it was built as-is.
- Source builds depend on git dependencies pinned in `Cargo.toml` under `github.com/webfold-ai/*`.
- No gate in this repository has run the packaging recipes.
- Licence: Apache-2.0. The packages install the standard Apache-2.0 text from `LICENSE`.
