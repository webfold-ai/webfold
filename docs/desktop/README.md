# Desktop and mobile computer use (formerly AT-SPI2-cua)

> **This was the `webfold-ai/AT-SPI2-cua` repository and is now part of webfold.** The crates live in
> [`src/crates/`](../../src/crates), these docs in `docs/desktop/`, and the container, lab and Nix material in
> `deploy/docker/desktop/`, `deploy/lab/desktop/` and `deploy/nix/`. Its full history is in this repository's log
> (`git log --follow -- src/crates/<crate>/...`). The code is Apache-2.0, like the rest of webfold
> (see the root [`LICENSE`](../../LICENSE)); the pieces taken from tapflow keep their MIT notice in
> [`docs/third-party/tapflow-MIT.txt`](../third-party/tapflow-MIT.txt).
>
> **Not yet wired into the merged tree:** the container smoke targets (`deploy/docker/desktop/`) and the
> standalone Nix flake (`deploy/nix/`) were written for a self-contained workspace. A container
> build now needs the whole webfold workspace and its git dependencies, and the Nix packaging
> belongs in the root `flake.nix`. Both are unverified here and listed as follow-up work. Build and
> test the crates with `cargo` from the repository root.

![AT-SPI2-cua social preview](assets/social-card.png)

Structural computer-use bindings for Linux/GNOME agents. No screenshots, no
vision-language pixel-guessing — perception comes from the AT-SPI2
accessibility bus and action goes through accessibility interfaces first and
through the kernel via `/dev/uinput` only when no interface can carry it, so it
works on Wayland.

One backend, three faces. Every face serves the same contract, so an agent sees
the same observations, offers, refusals and audit trail whichever door it used:

| face | binary | transport |
| --- | --- | --- |
| MCP server | `atspi-kbm-mcp` | JSON-RPC 2.0 over stdio, for MCP clients |
| CUA adapter | `cua-adapter` | one JSON request per line on stdin/stdout |
| Ego-lite | `atspi-ego-lite` | line-delimited JSON on a loopback Unix socket, token-gated, with rate and wallclock budgets |

## Architecture

```
Agent  ──JSON──▶  face (mcp-server | cua-adapter | atspi-ego-lite)
                     │
          ┌──────────┴──────────┐
          ▼                     ▼
 atspi-perception        atspi-perception::uinput
 (org.a11y.Bus,          (/dev/uinput,
  atspi + zbus)           evdev; bridge
                          implements the
                          actuator trait)
```

### Crates

- `src/crates/atspi-perception` — the contract and the guard chain.
  - `agent.rs` — the wire types: observations, offers, the eight action kinds,
    verification levels, burst types and the error taxonomy.
  - `session.rs` — `DesktopSession`: observe, offer, act, burst. Every act runs
    identity → offer → scope → live re-identification → disabled check →
    safety gate → side effect → verification → audit.
  - `verify.rs` — what an act's own check proved. Pure.
  - `audit.rs` — the bounded audit trail and execution incidents. Pure.
  - `wire.rs` — the burst and verification JSON, parsed the same way on every face. Pure.
  - `tree.rs` / `actuate.rs` — bus reads and accessibility-interface actuation.
- `src/crates/atspi-perception::uinput` — the `/dev/uinput` pointer and keyboard. `bridge.rs`
  is the one implementation of the HID actuator trait, shared by all three faces.
- `src/crates/mcp-server` — the three faces (see above).
- `src/crates/atspi-perception/src/bin/atspi-controls.rs` (feature `controls`) — a mutation-control gate: it breaks each critical
  guard in turn and checks that the live suite turns red.

### Crate map (after the fold)

The desktop lane was 25 crates; the audit that motivated the fold found many tiny ones that only
make sense together. Where each went (git history follows through `git log --follow`):

| Was | Now |
| --- | --- |
| `input-gate` | `computer-takeover::input` |
| `uinput-action`, `x11-action`, `wayland-action` | `atspi-perception` modules `uinput`, `x11`, `wayland` (features of the same names; `x11` and `wayland` imply `uinput`) |
| `computer-a11y` | `atspi-perception::private_bus` (feature `private-bus`) |
| `atspi-controls` | `atspi-perception` binary `atspi-controls` (feature `controls`) |
| `computer-mobile-core`, `mobile-perception`, `mobile-action`, `mobile-tools`, `computer-adb`, `computer-scrcpy` | `computer-mobile` (modules `perception`, `action`, `tools`, `adb`, `scrcpy`) |
| `computer-rfb`, `computer-x11` | `computer-display` (the `x11` module is feature `x11`) |
| `computer-wasm` | `computer-exec::wasm` (feature `wasm`; the gateway enables it) |

Unchanged: `atspi-perception`, `computer-takeover`, `computer-session`, `computer-audit`,
`computer-gateway`, `computer-oci`, `computer-microvm`, `computer-exec`, `computer-android`,
`mcp-server`. `computer-android` stays out of `computer-mobile`: it uses `computer-session`, which
uses the mobile core, so folding it in would be a cycle. Older documents in this directory (for
example `computers/mobile.md`) and commit messages use the names in the left column.

## Computers

A sandbox *Computer* is an isolated Linux desktop session that an agent drives with the faces above,
which a human can **watch live**, **take over** (mouse and keyboard) and **hand back**. Agent and
human never inject at the same time: a fenced arbiter decides, every change of hands is in a
hash-chained audit log, and a `view` token's input is dropped on the server.

| crate | role |
| --- | --- |
| `computer-takeover` | the arbitration state machine, fencing epochs, audit chain (pure, no unsafe) |
| `computer-display` | server-side RFB 3.8 for noVNC (Raw, ZRLE), bounded parser, no display dependency |
| `computer-display::x11` | private Xvfb with a cookie, `GetImage`/XDamage frames, XTEST input |
| `computer-session` | backends, hardened workloads (Landlock, `no_new_privs`, rlimits), capability tokens, the `Computer` |
| `computer-gateway` | the HTTP/WebSocket service (`computer-gateway --config FILE.json`) |

`atspi-perception::x11` gains an optional `InputGate`, so an `X11Bridge` built with `with_gate` refuses agent
actions while a human holds the desktop. Without a gate nothing changes.

```sh
cargo test -p computer-takeover -p computer-display -p computer-display::x11 -p computer-session -p computer-gateway \
    --features computer-session/x11-action-gate     # needs Xvfb on PATH; no AT-SPI bus, no /dev/uinput
```

The local backend is the *process* tier: it shares the host kernel and network, and the API says so.
Untrusted tenant code needs the micro-VM tier, which is not built. Architecture, wire protocol,
threat model (each control labelled enforced+tested, enforced-untested or documented-only) and the
list of what is not done: [`computers/README.md`](computers/README.md). Configuration,
limits, metrics, runbook: [`computers/OPERATIONS.md`](computers/OPERATIONS.md). Browser
viewer notes (noVNC-compatible; no UI code in this repo): [`computers/viewer.md`](computers/viewer.md).

## Actions

Each action is offered per element only when the element really implements the
interface that carries it. An offer the host cannot perform is still listed,
marked unsupported with the reason.

| kind | carried by | data |
| --- | --- | --- |
| `click` | `Action` interface (default action by name) | none |
| `perform` | `Action` interface, reports the action name it used | none |
| `fill` | `EditableText.set_text_contents` | `{"text"}` |
| `setvalue` | `EditableText`, same write as `fill` | `{"text"}` |
| `select` | `Selection.select_child` or `Value.set_current_value` | `{"child_index"}` or `{"value"}` |
| `focus` | `Component.grab_focus`; offered on focusable, unfocused elements | none |
| `expand` | observation only: drills into a truncated node | none |
| `key` | `/dev/uinput` (needs `--uinput`) | `{"keys": ["ctrl", "s"]}` |
| `scroll` | `/dev/uinput` (needs `--uinput`) | `{"delta_y"}` and/or `{"delta_x"}`, in notches, \|n\| ≤ 50 |
| `drag` | `/dev/uinput` (needs `--uinput`) | `{"to_handle"}`, a destination from the same observation |

`key` reaches only the element that already has keyboard focus, so the way to
key an element is `focus` first, then `key` on the focused element from the
observation that `focus` returned. Key names are a-z, 0-9, `ctrl`, `shift`, `alt`, `super`, `enter`, `tab`,
`esc`, `space`, `backspace`, `delete`, `insert`, `home`, `end`, `pageup`,
`pagedown`, the arrows, and `f1`–`f12`. An unknown name is refused, never guessed.

## Verification levels

Every act takes a `verify` level. The default is `final`.

- `none` — no check; the result says so.
- `final` — `fill` and `setvalue` read the text back and report whether it
  matches. Other kinds are reported as `evidence-only`, never as success.
- `strict` — as `final`, and every other kind must change its target element's
  states, text, value or selection. An identical target is reported
  `passed: false`, with the reason that this is not proof the act failed, since
  its effect may be elsewhere. A check that cannot be made at all also fails.

## Safety gate

After the existing checks and before any side effect, the gate refuses what
the accessibility tree cannot show on its own:

- an element that is not `showing` (not checked for `select`, whose items are
  legitimately off-screen until their combo box opens, nor for `expand`, which
  is observation only);
- a `key` whose target is not `focused`, since keystrokes go to the focused widget;
- a `key`, `scroll` or `drag` whose application has no `active` window, since
  synthesized input lands in whichever window has focus — and an unreadable
  window state is treated as unsafe.

A refusal returns `safety_gate` with the reason, and nothing is sent.
Observe-time `deny` fragments remove the action from any element whose name
matches; the element stays visible, marked unsupported with the reason.

## Bursts

`act_burst` (MCP) and `burst` (CUA adapter and ego-lite) run up to 8 acts back
to back on one observation, for transient UI where a round trip per step would
miss the moment. Every step is pinned to the same revision and passes every
per-step check, including live re-identification, so a step whose element has
changed is refused rather than run blind. Steps stop at the first refusal or failure by
default; the rest are reported `skipped`. Ego-lite charges a burst against its
budgets once per step.

## Audit trail and incidents

Every act attempt is recorded in order with its outcome. A refusal or failure
opens an incident; a later performed act closes every open incident and names
the act that closed it (`resolved_by`). Read it with the `session_log` tool on
the MCP face, or the `session_log` method on the adapter and ego-lite. The log
keeps the newest 256 entries.

## Building

```sh
cargo build --release -p mcp-server
```

Binaries land in `target/release/`: `atspi-kbm-mcp`, `cua-adapter` and `atspi-ego-lite`.

## Running

The host process needs:
- a running session bus with `org.a11y.Bus` (any GNOME desktop session)
- for HID actions only: read/write on `/dev/uinput` (add the user to a `uinput`
  group, or run with `CAP_SYS_ADMIN` inside a sandbox)

```sh
target/release/atspi-kbm-mcp                       # MCP over stdio
target/release/cua-adapter --allow gedit --uinput  # line-delimited JSON
target/release/atspi-ego-lite --socket "$XDG_RUNTIME_DIR/cua.sock" --token … --allow gedit --uinput
```

`--allow` is required for the two standalone faces and may be repeated. There
is no whole-desktop mode. `--deny` may be repeated on either. `--uinput` is
off by default: without it, `key`, `scroll` and `drag` are offered as
unsupported, and an act that asks for one anyway fails closed.

## Testing

Three layers, separated by which system facilities they need.

### Unit (`cargo test --lib --bins`)

Pure-Rust assertions on the contract, the guard chain, the verification and
audit logic, the safety verdicts, the key-name table, the wire parsers and the
budgets. No bus, no display, no `/dev/uinput`. Runs in any CI.

### Live (`ATSPI_LIVE_FIXTURE=1`)

`src/crates/atspi-perception/tests/live_desktop.rs` and the MCP live tests drive the
real accessibility bus against one disposable fixture window. They need a GNOME
or AT-SPI session with the fixture running, and they refuse to run without the
environment variable. Run them inside a container or VM: `/dev/uinput` synthesizes
real input, so a runaway test would fight your cursor.

### Containerized smoke (`make smoke-alpine` / `make smoke-debian`)

Spins up Xvfb + a session D-Bus + a `gtk4-demo` fixture inside a container,
launches the MCP server, pipes `initialize` and `tools/list` through it, and
asserts the responses. Verifies that the binary boots end-to-end against the
AT-SPI bus stack on each distro.

| target            | base image          | idle RSS  |
| ----------------- | ------------------- | --------- |
| `smoke-alpine`    | `alpine:3.20`       | ~150 MB   |
| `smoke-debian`    | `debian:bookworm-slim` | ~600 MB |

## Status

Shipped in this revision: the seven-tool MCP surface (three read-only tools for the tree, and observe, act, burst and session log for the desktop session; the legacy `click_element` and `type_text`, which bypassed the session's policy, are gone); the same observe and act
contract on the adapter and ego-lite; every action kind bound on every face;
uinput wired on every face through one bridge; verification levels; the
safety gate; deny fragments; bursts; the audit trail with incidents.

Not built, and deliberately out of this crate:

- **Planner / Operator / Checker.** Multi-agent plan execution is the agent's
  job. This backend supplies the verification and the audit trail that such a
  loop needs, not the loop itself.
- **Vision and OCR element location.** No pixel path exists here. The gate
  reasons only from accessibility state.
- **Shared history compression.** The audit trail keeps the newest 256 entries
  verbatim. There is no summarization.
- **Flash and Pro execution profiles.** The verification level is the knob for
  the same trade-off: `none` and `final` are the fast path, `strict` the checked one.

Known limits: the uinput pointer's position is tracked by this process only, so a
cursor moved by anything else makes the next absolute move land in the wrong place.
The live suite has not been run in the environment that produced this revision;
see the pull request for what was and was not exercised.
