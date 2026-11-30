# deploy/nix: reproducible Crane builds for the desktop-lane crates (AT-SPI2-cua)

A Crane flake (`lib/toolchain.nix`, `lib/pipeline.nix`, `scripts/repro-check.sh`) that builds the desktop-lane crates with
the sandbox on and one derivation per gate. This workspace is self-contained (no git dependencies), so only the
`pipeline` builder is used. `rust-toolchain.toml` pins the compiler (1.97.0); the flake reads it, so rustup and Nix
cannot disagree. The main webfold flake is `flake.nix` at the repository root (docs/NIX.md).

```sh
nix build ./deploy/nix#cua-adapter ./deploy/nix#atspi-ego-lite ./deploy/nix#atspi-kbm-mcp   # the three faces
nix build ./deploy/nix#sbom                                                    # CycloneDX 1.5
nix build ./deploy/nix#checks.x86_64-linux.atspi2-cua-{fmt,clippy,test,doc,deny,audit}   # one derivation per gate
nix develop ./deploy/nix                                                       # pinned toolchain + cargo-deny/audit
deploy/nix/scripts/repro-check.sh ./deploy/nix#cua-adapter                            # rebuild twice, compare bytes
```

Only git-tracked files are visible to `./deploy/nix`. Builders should run with the sandbox on and without
`accept-flake-config`.

## Results (x86_64-linux)

All six gates pass; the three binaries and the SBOM rebuild bit-identically. Running them found real things:

- **fmt** failed on pre-existing drift in `atspi-perception::uinput/src/pointer.rs`: fixed, not excluded.
- **audit** found RUSTSEC-2026-0194/-0195 (`quick-xml 0.39.3`) and unsound `anyhow`/`event-listener`.
  Upgrading `atspi` 0.26 → 0.30 and patch-bumping the two crates cleared the unsound ones. The `quick-xml`
  path is `atspi-common → zbus-lockstep → zbus_xml`, compile-time XML on static files with no runtime
  untrusted-XML path, and the fix needs `zbus 6`, which `atspi 0.30` does not yet use. Those two, plus the
  zbus-merge "unmaintained" notices (RUSTSEC-2026-0370/-0371/-0372), are ignored in `deny.toml` with the
  reasoning and a TODO to drop them when `atspi` moves to zbus 6.
- **doc** (rustdoc warnings denied) failed on four broken intra-doc links: fixed.
- **deny** exposed that workspace crates lacked `publish = false`, so path deps counted as wildcards. The
  sandbox gate did not report this, but `cargo deny` run locally did; set `publish = false` on every crate.
  The gate was checked to fail on a deliberately broken license list.
- `atspi 0.30` made `ObjectRef` names optional. Unaddressable children are skipped, and an unreadable
  parent chain fails closed as "unsafe". Live AT-SPI suite on the new stack: 18 of 18.

## Desktop images

`deploy/nix/images.nix` builds the container images the live tests run in, replacing the 24 GB third-party
`cua-xfce` image. Headless sway (wlroots, pixman renderer), a session D-Bus, AT-SPI, a virtual
keyboard and pointer (`vinput`), and the three faces. No Xwayland, no swaybg, no systemd-aware sway/seatd/dbus/AT-SPI, no
libinput Python tools.

    nix build ./deploy/nix#cua-desktop-oci        # runtime
    nix build ./deploy/nix#cua-desktop-test-oci   # runtime + GTK3 fixture window
    docker load -i result && docker run --rm cua-desktop:nix

| image | size on disk (`docker image inspect`) |
|---|---|
| `cua-desktop:nix` | 467 MB |
| `cua-desktop-test:nix` | 1.1 GB (GTK3, Python/PyGObject, fonts) |

Sizes are the extracted size Docker reports, not the tarball: Nix store hardlinks make the tarball
look about half as large. Verified in the test image: the session boots as uid 65534 and
`deploy/docker/desktop/wayland/adapter_check.py --wayland` types `ok` into the fixture and reads it back.
A generic OCI helper is not used because it cannot set env, writable runtime dirs or a passwd entry.
