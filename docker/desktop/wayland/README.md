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
for t in live_desktop:atspi-perception live_wayland:wayland-action live_x11:x11-action; do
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
docker cp docker/wayland cua-xfce:/root/wayland
docker exec cua-xfce sh -c 'cat /root/wayland/supervisord-wayland.conf >> /etc/supervisor/conf.d/supervisord.conf && supervisorctl reread && supervisorctl update'
```

## Running the live checks

```sh
sh docker/wayland/run-matrix.sh            # X11 matrix, then Wayland matrix
sh docker/wayland/run-matrix.sh wayland    # one desktop only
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
| `--uinput` | `uinput-action` | kernel HID device | `/dev/uinput` (not available on this host) |
| `--xtest` | `x11-action` | X server XTEST, the input stack real devices feed | an X display with XTEST and the evdev keymap |
| `--wayland` | `wayland-action` | wlroots virtual keyboard and pointer | sway, labwc or hyprland |

All three implement `atspi_perception::UinputActuator`, so safety gates, freshness checks and the
audit trail are shared. The flags are mutually exclusive. `x11-action` checks the keymap offset when
it connects and refuses a server whose layout differs. `wayland-action` sends the keymap as XKB
source, so it links no libxkbcommon. Protocol XML is vendored under `docker/wayland/protocols/`.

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

## Gaps that remain

- **`cua-driver` foreground input on Wayland is refused.** Its Wayland input path needs a companion
  compositor, `cua-compositor`, which this image does not ship. Its strings confirm the dependency.
  Fetching it from GitHub was denied by the egress policy (`api.github.com` returned 403), so it was
  not installed. `cua-driver` perception on Wayland works.
- **Real `/dev/uinput` injection is untested.** The host kernel is built with `CONFIG_INPUT_UINPUT`
  unset, and the container shares that kernel. The uinput path has unit tests only. The XTEST and
  Wayland paths carry real synthesized input in this environment.
