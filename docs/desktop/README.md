# AT-SPI2-kbm-agents

![AT-SPI2-cua social preview](assets/social-card.png)

Structural computer-use bindings for Linux/GNOME agents. No screenshots, no
vision-language pixel-guessing — perception comes from the AT-SPI2
accessibility bus and action goes through the kernel via `/dev/uinput`, so it
works on Wayland.

Exposed to LLM agents over the Model Context Protocol (MCP) via stdio.

## Architecture

```
Agent  ──JSON-RPC──▶  mcp-server (stdio)
                         │
              ┌──────────┴──────────┐
              ▼                     ▼
     atspi-perception        uinput-action
     (org.a11y.Bus,          (/dev/uinput,
      atspi + zbus)            evdev)
```

### Crates

- `crates/atspi-perception` — connects to `org.a11y.Bus`, walks the
  accessibility tree, returns `UiNode`s with bounds, role, state, and an
  opaque `handle`. Handles are staleness-checked: each one is minted against
  a fingerprint of the element's role/name/bounds at observation time, and
  re-validated against a fresh read before `click_element`/`expand_element`
  are allowed to act on it — an element that moved, resized, or vanished
  invalidates its handle rather than being acted on blind.
- `crates/uinput-action` — opens a virtual mouse + keyboard via `/dev/uinput`.
  Wayland cannot block these because the kernel surfaces them as real HID
  events.
- `crates/mcp-server` — JSON-RPC 2.0 stdio server exposing five tools:
  `get_ui_tree`, `find_elements`, `expand_element`, `click_element`,
  `type_text`. `get_ui_tree` returns a depth-limited skeleton by default
  (`truncated: true` on any node with unwalked children) — call
  `expand_element` on its handle to drill in, rather than requesting a large
  depth up front.

## Building

```sh
cargo build --release -p mcp-server
```

Binary lands at `target/release/atspi-kbm-mcp`.

## Running

The host process needs:
- a running session bus with `org.a11y.Bus` (any GNOME desktop session)
- read/write on `/dev/uinput` (add the user to a `uinput` group, or run with
  the `CAP_SYS_ADMIN` capability inside a sandbox)

```sh
target/release/atspi-kbm-mcp
```

It speaks newline-delimited JSON-RPC on stdin/stdout. Wire it into Claude
Code, OpenCode, or any MCP-aware client as a stdio MCP server.

## Testing

Three layers, separated by which system facilities they need.

### Unit (`make test`)

Pure-Rust assertions on `UiNode`/`Bounds`/`NodeRef`, JSON-RPC framing, and
the static MCP tool schema. No bus, no display, no `/dev/uinput`. Runs in
any CI.

### Containerized smoke (`make smoke-alpine` / `make smoke-debian`)

Spins up Xvfb + a session D-Bus + a `gtk4-demo` fixture inside a container,
launches the MCP server, pipes `initialize` and `tools/list` through it,
and asserts the responses. Verifies that the binary boots end-to-end against
the AT-SPI bus stack on each distro.

| target            | base image          | idle RSS  |
| ----------------- | ------------------- | --------- |
| `smoke-alpine`    | `alpine:3.20`       | ~150 MB   |
| `smoke-debian`    | `debian:bookworm-slim` | ~600 MB |

### Interactive (`make shell-alpine` / `make shell-debian`)

Same image, but drops you into a shell with the bus and fixture already
running. Useful for poking the AT-SPI tree manually with `accerciser` or
`busctl --user call org.a11y.atspi.Registry ...`, then re-running the
binary by hand.

### Why never on the host?

`/dev/uinput` synthesizes real input events — a runaway test will fight
your cursor and accept dialogs you didn't see. Always run integration
tests in a container or VM.

## Status

Tree-walk, handle/staleness checking, and uinput synthesis are implemented —
see `tree.rs`, `registry.rs`, and `pointer.rs` / `keyboard.rs`. Still narrow:
no scroll/drag/modifier-key input, no post-action re-observation, no session
audit trail — see the crate-level docs for the current tool surface.
