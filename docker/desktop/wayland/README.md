# Running AT-SPI2-cua in the desktop container, on X11 and Wayland

Two things had to change to run the crate in the `trycua/cua-xfce` container (Debian 12, glibc 2.36)
and to test a Wayland session, not just X11.

## 1. glibc: build static musl binaries

A glibc build made on the host links against GLIBC_2.39 and does not start in the container. The
crate graph has no C `-sys` dependencies (the only `-sys` crate is the pure-Rust `linux-raw-sys`), so
a fully static musl build works and runs anywhere:

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl \
    --bin atspi-kbm-mcp --bin cua-adapter --bin atspi-ego-lite
cargo test  --release --target x86_64-unknown-linux-musl --test live_desktop --no-run
```

The binaries are `static-pie` (about 4 MB each) and need no glibc. Verified with `file`.

## 2. Wayland: a headless wlroots session with a virtual keyboard

```sh
# as root in the container; the desktop runs as user cua
sh docker/wayland/setup.sh
```

This installs sway, builds two small clients from the wlroots virtual-keyboard and virtual-pointer
protocols, starts sway on the headless backend, and attaches a persistent virtual keyboard and pointer
to its seat.

Why the virtual devices matter: with no input device, the seat advertises `capabilities: 0`. GTK then
never receives keyboard focus and never publishes the AT-SPI `focused` state, so the focus-dependent
live test fails even though the adapter is correct. With the virtual keyboard attached the seat reports
pointer and keyboard, and the test passes.

`vtype` types text into the focused surface through the same protocol:

```sh
XDG_RUNTIME_DIR=/run/user/1001 WAYLAND_DISPLAY=wayland-1 ~/wayland-input/vtype "echo hi" --enter
```

## Results (container, this commit)

| Check | Result |
|---|---|
| Live desktop suite, X11 (Xtigervnc, XFCE) | not re-run after the musl build |
| Live desktop suite, Wayland (sway, GTK fixture) | 18 / 18 pass |
| Typing into a focused GTK terminal through the compositor | works (screenshot-verified) |
| `cua-driver` perception on Wayland (`get_window_state`) | works, 19 elements |
| `cua-driver` foreground input on Wayland | refused: needs its `cua-compositor` helper, which this image does not ship |

## Limits

- `/dev/uinput` does not exist in this VM, so kernel HID injection (the path `uinput-action` uses) is
  untested. The live test that names synthesized input checks focus and the refusal gates, not a real
  HID key press.
- Nothing in the crate yet speaks the wlroots virtual-keyboard protocol. Wayland typing works through
  `vtype`, which is a test client, not an actuator the MCP faces can call.
- The session is started by hand and does not survive a container restart. Re-run `setup.sh`.
