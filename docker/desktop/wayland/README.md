# AT-SPI2-cua in the desktop container: X11, Wayland, and typing through the compositor

The crate runs in the `trycua/cua-xfce` container (Debian 12, glibc 2.36) on both an X11 desktop
and a native Wayland session, and it can drive input through either.

## Build: static musl binaries

A glibc build made on the host needs GLIBC_2.39 and does not start in the container. The crate
graph has no C `-sys` dependencies (the only `-sys` crate is the pure-Rust `linux-raw-sys`), so a
static musl build runs anywhere:

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl \
    --bin atspi-kbm-mcp --bin cua-adapter --bin atspi-ego-lite
cargo test  --release --target x86_64-unknown-linux-musl --test live_desktop --no-run
cargo test  --release --target x86_64-unknown-linux-musl -p wayland-action --test live_wayland --no-run
```

The binaries are `static-pie` and need no glibc (checked with `file`).

## Wayland session

```sh
# as root inside the container; the session runs as user cua
FIXTURE=1 sh docker/wayland/setup.sh   # FIXTURE=1 also starts the test window
. /home/cua/wayland-session.env        # XDG_RUNTIME_DIR, WAYLAND_DISPLAY, the two bus addresses
```

`setup.sh` is idempotent. It starts, in order: a session D-Bus, the AT-SPI launcher and registry on
it, sway on the headless wlroots backend, and `vinput`, which keeps a virtual keyboard and pointer
on the seat. Each step checks for a live process, not a leftover socket, and the script exits
non-zero if any step fails. Processes do not survive a container restart, so run the script again
after one.

Why the virtual devices matter: without an input device the seat advertises `capabilities: 0`. GTK
then never receives keyboard focus and never publishes the AT-SPI `focused` state, so
focus-dependent checks fail even though the adapter is correct. With them the seat reports
pointer and keyboard (capabilities 3).

## Typing through the compositor: `WaylandBridge`

`crates/wayland-action` implements `atspi_perception::UinputActuator`, the same trait the
`/dev/uinput` bridge implements. The faces select it with `--wayland` (`cua-adapter` and
`atspi-ego-lite`; the two are mutually exclusive with `--uinput`). Safety gates, freshness checks and
the audit trail are unchanged, because the bridge sits behind the same `DesktopSession::act` path.

It uses the wlroots virtual-keyboard and virtual-pointer protocols. The keymap is sent as XKB
source, so no libxkbcommon is linked and the static build holds. Protocol XML is vendored under
`docker/wayland/protocols/`, which keeps setup offline.

`vtype` is a small test client for the same protocol:

```sh
XDG_RUNTIME_DIR=/run/user/1001 WAYLAND_DISPLAY=wayland-1 ~/wayland-input/vtype "echo hi" --enter
```

## Results at this commit

| Check | Result |
|---|---|
| Unit tests, whole workspace | pass |
| Mutation-control gate (`atspi-controls`) | 16 / 16 mutants turn it red; clean source green |
| Live AT-SPI suite, X11 desktop, static musl build | 18 / 18 |
| Live AT-SPI suite, Wayland session (sway), static musl build | 18 / 18 |
| `WaylandBridge` live test: Tab to the entry, type `ok` through the compositor, read `wl-ok` back | pass |
| `cua-adapter --wayland`, driven over its JSON protocol: focus, Tab, two keys into the entry | works |
| `cua-driver` perception on Wayland (`get_window_state`) | works, 19 elements |

## Gaps that remain, and why

- **`cua-driver` foreground input on Wayland is refused.** Its Wayland input path needs a companion
  compositor, `cua-compositor`, which this image does not ship. Its strings confirm the dependency.
  Fetching it from GitHub was denied by the egress policy (`api.github.com` returned 403), so it was
  not installed. Perception through `cua-driver` works.
- **Real HID injection through `/dev/uinput` is untested.** The host kernel is built with
  `CONFIG_INPUT_UINPUT` unset, and the container shares that kernel, so no uinput device can be
  created here. The uinput code path is covered by unit tests and the fake-actuator tests only.
  The Wayland path is the one that carries real synthesized input in this environment.
- **The entry offers no `focus` action in the AT-SPI perception layer.** Focus on the button before
  it is used, and Tab moves focus. This is a perception-rule choice in `session.rs`, not changed here.
