# AT-SPI2-kbm-agents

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
  accessibility tree, returns deterministic `UiNode`s with bounds, role,
  state, and stable ids.
- `crates/uinput-action` — opens a virtual mouse + keyboard via `/dev/uinput`.
  Wayland cannot block these because the kernel surfaces them as real HID
  events.
- `crates/mcp-server` — JSON-RPC 2.0 stdio server exposing four tools:
  `get_ui_tree`, `find_elements`, `click_element`, `type_text`.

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

## Status

Scaffold only. Tree-walk and uinput synthesis are stubbed pending
implementation — see `tree.rs` and `pointer.rs` / `keyboard.rs`.
