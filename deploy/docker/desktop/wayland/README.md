# AT-SPI2-cua in the desktop container: X11 and Wayland, with real synthesized input on both

The crate runs in the `trycua/cua-xfce` container (Debian 12, glibc 2.36). It drives input on an
X11 display through XTEST and on a native Wayland session through the wlroots virtual-input
protocols. Neither path needs `/dev/uinput`, which this host kernel cannot provide.

## Build: static musl binaries

A glibc build made on the host needs GLIBC_2.39 and does not start in the container. The crate
graph has no C `-sys` dependencies, so a static musl build runs anywhere:

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl \
    --bin cua-adapter --bin atspi-ego-lite --bin atspi-kbm-mcp
for t in live_desktop:atspi-perception live_wayland:atspi-perception::wayland live_x11:atspi-perception::x11; do
    cargo test --release --target x86_64-unknown-linux-musl -p "${t#*:}" --test "${t%%:*}" --no-run
done
```

The binaries are `static-pie` and need no glibc (checked with `file`).

## The desktop stack

`setup.sh` brings up everything the live tests need, in order, and is idempotent:

1. a session D-Bus daemon that stays up after the script exits;
2. the AT-SPI launcher and registry on that bus, checked by asking the bus, not by process name;
3. sway on the headless wlroots backend, with pixman rendering;
4. `vinput`, which keeps a virtual keyboard and pointer on the seat. Without it the seat advertises
   `capabilities: 0`, GTK never publishes the AT-SPI `focused` state, and focus checks fail.

It writes `/home/cua/wayland-session.env` with the bus addresses and the Wayland socket.

Boot: `supervisord-wayland.conf` adds a one-shot program that runs `setup.sh` when the container
starts. Install it once, with the directory copied into the container:

```sh
docker cp deploy/docker/desktop/wayland cua-xfce:/root/wayland
docker cp src/crates/atspi-perception/tests/fixture/fixture_window.py cua-xfce:/root/wayland/
docker exec cua-xfce sh -c 'cat /root/wayland/supervisord-wayland.conf >> /etc/supervisor/conf.d/supervisord.conf && supervisorctl reread && supervisorctl update'
```

## Running the live checks

```sh
sh deploy/docker/desktop/wayland/run-matrix.sh            # X11 matrix, then Wayland matrix
sh deploy/docker/desktop/wayland/run-matrix.sh wayland    # one desktop only
```

Each matrix replaces the running fixture window with its own, because the AT-SPI suite needs
exactly one in-scope window. A matrix runs three checks:

- the AT-SPI live suite (`live_desktop`, 18 tests);
- the actuator live test (`live_x11` or `live_wayland`): focus the entry through AT-SPI, type `ok`
  through the actuator inside `DesktopSession::act`, and read the value back;
- `adapter_check.py`: the same typing, driven over `cua-adapter`'s JSON protocol with the flag
  under test (`--xtest` or `--wayland`).

## The three input backends

| Flag | Crate | Route | Needs |
|---|---|---|---|
| `--uinput` | `atspi-perception::uinput` | kernel HID device | `/dev/uinput` (not available on this host) |
| `--xtest` | `atspi-perception::x11` | X server XTEST, the input stack real devices feed | an X display with XTEST and the evdev keymap |
| `--wayland` | `atspi-perception::wayland` | wlroots virtual keyboard and pointer | sway, labwc or hyprland |

All three implement `atspi_perception::UinputActuator`, so safety gates, freshness checks and the
audit trail are shared. The flags are mutually exclusive. `atspi-perception::x11` checks the keymap offset when
it connects and refuses a server whose layout differs. `atspi-perception::wayland` sends the keymap as XKB
source, so it links no libxkbcommon. Protocol XML is vendored under `deploy/docker/desktop/wayland/protocols/`.

## Results at this commit

| Check | X11 | Wayland |
|---|---|---|
| AT-SPI live suite, static musl build | 18 / 18 | 18 / 18 |
| Actuator live test (keys reach the entry, value read back) | pass | pass |
| `cua-adapter` JSON protocol, typing `ok` into the entry | pass (`--xtest`) | pass (`--wayland`) |
| `cua-driver` perception (`get_window_state`) | not run here | 19 elements |

Also at this commit: the workspace unit tests pass, and the mutation-control gate (`atspi-controls`)
passes 16 / 16. Note on focus: the entry is offered `focus` whenever it is focusable and not already
focused, so the live checks focus it directly. An earlier version of these notes said the entry had
no focus action; that was wrong, and the earlier failure was the entry already holding focus.

## cua-driver on Wayland: what works and what does not

`cua-driver` uses its native Wayland backend only when `CUA_DRIVER_RS_ENABLE_WAYLAND=1` is set; without
it the driver falls back to XWayland. `driver-check.sh` runs the foreground checks against the fixture
window and prints the driver's own reason for each failure:

```sh
sh /root/wayland/driver-check.sh      # run in the container after setup.sh
```

Verified at cua-driver 0.12.3 on sway, with no cua-compositor and no portal backend:

| Input | Route | Result |
|---|---|---|
| Foreground pointer click by pixel | wlr virtual-pointer, after foreign-toplevel activation | **works** (check box toggled) |
| Foreground keyboard (`type_text`, `press_key`) | libei through the desktop portal | blocked: no portal backend implements RemoteDesktop |
| Background keyboard and pointer | needs `cua-compositor`, a focus-free backend | refused with `background_unavailable` |

Pixel coordinates are screenshot coordinates, which include the window's title bar; AT-SPI frames do not.
`driver-check.sh` adds the 27 px title bar of the fixture window (`TITLEBAR_PX`).

## Gaps that remain

- **Keyboard input through cua-driver is blocked on this image.** Foreground keys go through libei,
  which waits on the RemoteDesktop portal. The image installs `xdg-desktop-portal` and its GTK backend,
  and the GTK backend does not implement RemoteDesktop. A backend that does (GNOME or KDE) would need a
  matching compositor, and it would still need consent. Background keys need `cua-compositor`.
- **`cua-compositor` is not in the image.** The background path needs it. Its release download from
  GitHub was refused by the egress policy (403), so it was not installed.
- **A daemon file-descriptor leak on Wayland.** Each foreground keyboard call waits 20 s on the libei
  worker. After repeated calls the daemon held 534 descriptors (limit 1024), and the cursor-overlay thread
  panicked with `dup(...) failed: Too many open files`. Restart the daemon after keyboard attempts.
- **Real `/dev/uinput` injection is untested.** The host kernel is built with `CONFIG_INPUT_UINPUT` unset,
  and the container shares that kernel, so no uinput device can exist here. The uinput path has unit
  tests only.
