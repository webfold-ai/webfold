# Computer settings, viewports and the touch extension

Every setting that shapes a Computer's display, streaming, input, limits or hardening is named here,
says where it is set, who may change it and how soon the change takes effect. The typed model is
`src/crates/computer-session/src/settings.rs`; the HTTP surface is `src/crates/computer-gateway/src/settings.rs`
and `viewport.rs`; the live update path is `src/crates/computer-session/src/computer_settings.rs`.
`GET /v1/settings/schema` returns the same table as JSON (generated from the code, so the two cannot
drift; a test fails if a field is missing from this file).

## Where a setting can be set

| where | what it means |
|---|---|
| **create** | `POST /v1/computers` body: `width`, `height`, `workload`, `max_lifetime_secs`, `idle_timeout_secs`, `settings` (the JSON form below), `hardening` (the create-only modes below). |
| **runtime** | `PATCH /v1/computers/{id}/settings`, applied to the running Computer. |
| **gateway config** | `computer_defaults` in the gateway configuration: the settings every Computer starts with, beneath what its creator asks for. Checked when the configuration loads. |
| **create only** | fixed when the Computer is created. `display.max_width`, `display.max_height` (the framebuffer is allocated for them), `adjustable`, and the hardening modes. |

Precedence at creation: the gateway's own floor (`max_fps`, `ping_interval_ms`, `stream_idle_timeout_ms`,
`rate_input`, `max_streams_per_computer`), then `computer_defaults`, then the creator's `settings`.
The last one wins field by field.

## Who may change what

Scopes are the existing capability tokens (`view`, `control`, `operator`, `agent`).

* `view` and `agent` read settings (`GET …/settings`) and change nothing.
* `control` changes the **view side** (`viewport.default_view.*`) and, while
  `viewport.resize_policy` is `control`, the **display size, rotation, dpi and refresh**. It cannot
  change anything that affects streaming limits, input, hardening or the policy itself.
* `operator` may change every runtime field, subject to the monotone-hardening rule below.
* Any change by any scope to a field outside its scope is refused with `403 forbidden_field`, naming
  the field. Every refusal is written to the audit (`settings_changed`, outcome `denied`, with the code).

### The monotone-hardening rule

Some settings are *hardening*: a smaller `limits.pids_max` is tighter, `input.touch = false` is tighter,
`viewport.resize_policy = locked` is tighter, and so on. A runtime change may tighten any of them. It may
**not** loosen one (`409 loosens_hardening`) unless the Computer was created with that key in
`adjustable`. The keys and what each unlocks:

| adjustable key | fields it unlocks for loosening |
|---|---|
| `max_pixels` | `display.max_pixels` |
| `max_streams` | `limits.max_streams` |
| `timeouts` | `limits.idle_timeout_secs`, `limits.max_lifetime_secs`, `limits.takeover_idle_timeout_secs`, `limits.max_takeover_secs` |
| `input_rate` | `input.rate_per_second`, `input.rate_burst` |
| `touch` | `input.touch` |
| `resize_policy` | `viewport.resize_policy` (lifting a lock) |
| `memory` | `limits.memory_max_bytes` |
| `pids` | `limits.pids_max` |
| `cpu` | `limits.cpu_percent` |

Setting a limit to "no limit" (`null`) is the loosest move there is and needs the key. A locked
screen size (`viewport.resize_policy = locked`) refuses every size and rotation change (`409 size_locked`),
including a viewer's `SetDesktopSize`, and the operator cannot lift the lock unless `resize_policy` is
adjustable. The rule is enforced in one place (`settings::plan`), checked on every PATCH and at creation,
and covered by a randomised walk of 3000 patches (`a_random_walk_of_patches_never_leaves_the_valid_space_or_loosens`).

## The table

Ranges are inclusive. "Takes effect": **immediately** means on the display or the Computer at once;
**next frame** means open streams pick it up on their next update or tick; **next stream** means streams
opened afterwards; running workloads keep the environment they were started with.

| field | where | range | default | who may change | takes effect | security impact |
|---|---|---|---|---|---|---|
| `display.width` | create, runtime | 160..=4096 | 1280 | control (policy `control`), operator | immediately (RandR) | none on isolation; a resize is rate limited |
| `display.height` | create, runtime | 160..=4096 | 800 | control (policy `control`), operator | immediately (RandR) | as above |
| `display.max_width` | create only | 160..=4096 | 2560 | create | the framebuffer allocation | sets the largest size a viewer can ask for (memory bound) |
| `display.max_height` | create only | 160..=4096 | 2560 | create | the framebuffer allocation | as above |
| `display.max_pixels` | create, runtime | 25600..=16777216 | 4096000 | operator; loosen only if `max_pixels` adjustable | immediately | bounds width x height |
| `display.refresh_hz` | create, runtime | 10..=240 | 60 | control (policy `control`), operator | immediately (RandR mode) | none |
| `display.dpi` | create, runtime | 48..=480 | 96 | control (policy `control`), operator | immediately; `Xft.dpi` and the physical size; workloads started later get the scale | none |
| `display.rotation` | create, runtime | 0, 90, 180, 270 | 0 | control (policy `control`), operator | immediately; a quarter turn swaps width and height | none |
| `viewport.resize_policy` | create, runtime | `locked`, `operator`, `control` | `control` | operator; loosen only if `resize_policy` adjustable | immediately | who may resize the screen; `locked` is the tightest |
| `viewport.resize_per_min` | create, runtime | 1..=600 | 60 | operator | immediately | sustained screen changes per minute (all viewers) |
| `viewport.resize_burst` | create, runtime | 1..=60 | 6 | operator | immediately | screen changes back to back |
| `viewport.allow_view_requests` | create, runtime | bool | true | operator (tightening) | next frame | whether viewers may choose their own view |
| `viewport.default_view.crop` | create, runtime | `{x,y,w,h}` inside 16 bits, or null | null (whole screen) | control, operator | next frame | none (a viewer sees less of the screen) |
| `viewport.default_view.scale_percent` | create, runtime | 10..=100 | 100 | control, operator | next frame | none |
| `viewport.default_view.rotation` | create, runtime | 0, 90, 180, 270 | 0 | control, operator | next frame | none |
| `viewport.default_view.fit` | create, runtime | `{w,h}` 16..=4096, or null | null | control, operator | next frame | none |
| `stream.max_fps` | create, runtime | 1..=120 | 30 (gateway `max_fps`) | operator | next frame (token bucket refill) | CPU per viewer |
| `stream.burst` | create, runtime | 1..=32 | 3 | operator | next frame | an isolated change is shown at once |
| `stream.allow_zrle` | create, runtime | bool | true | operator | next frame | none (encoding choice) |
| `stream.adaptive_raw` | create, runtime | bool | true | operator | next frame | none |
| `stream.ping_interval_ms` | create, runtime | 1000..=300000 | 15000 | operator | next tick | liveness probing |
| `stream.idle_timeout_ms` | create, runtime | 5000..=3600000 | 60000 | operator | next tick | a silent viewer is closed after this |
| `input.rate_per_second` | create, runtime | 1..=10000 | 600 (gateway `rate_input`) | operator; loosen only if `input_rate` adjustable | next frame | bounds how fast a viewer can inject input |
| `input.rate_burst` | create, runtime | 1..=10000 | 300 | operator; loosen only if `input_rate` adjustable | next frame | as above |
| `input.touch` | create, runtime | bool | true | operator; loosen only if `touch` adjustable | next frame | touch and pen messages reach the desktop only when true |
| `limits.max_streams` | create, runtime | 1..=64 | 4 (gateway `max_streams_per_computer`) | operator; loosen only if `max_streams` adjustable | next stream | viewers at once |
| `limits.idle_timeout_secs` | create, runtime | 30..=86400 | 1800 | operator; loosen only if `timeouts` adjustable | immediately | the Computer closes after this long without activity |
| `limits.max_lifetime_secs` | create, runtime | 60..=86400 | 14400 | operator; loosen only if `timeouts` adjustable | immediately (the next tick) | a Computer's total life |
| `limits.takeover_idle_timeout_secs` | create, runtime | 5..=3600 | 300 | operator; loosen only if `timeouts` adjustable | immediately (the running takeover too) | a human who injects nothing loses control |
| `limits.max_takeover_secs` | create, runtime | 30..=86400 | 1800 | operator; loosen only if `timeouts` adjustable | immediately | the longest takeover |
| `limits.memory_max_bytes` | create, runtime | 16 MiB..=1 TiB, or null | 4 GiB | operator; loosen only if `memory` adjustable | immediately (cgroup `memory.max`) | per-Computer memory ceiling; cgroup hosts only |
| `limits.pids_max` | create, runtime | 8..=4194304, or null | 2048 | operator; loosen only if `pids` adjustable | immediately (cgroup `pids.max`) | per-Computer process count; cgroup hosts only |
| `limits.cpu_percent` | create, runtime | 1..=6400, or null | null | operator; loosen only if `cpu` adjustable | immediately (cgroup `cpu.max`) | CPU share; cgroup hosts only |

Adjustable keys: `max_pixels`, `max_streams`, `timeouts`, `input_rate`, `touch`, `resize_policy`,
`memory`, `pids`, `cpu` (the `adjustable` array in the create body).

### Create-only hardening modes

These are the `hardening` object of the create body. Each is a mode (`off`, `best_effort`, `required`)
or a profile; a creator may ask for **more** than the gateway floor, never less (`409 loosens_hardening`).

| mode | range | default | effect |
|---|---|---|---|
| `hardening.landlock` | off, best_effort, required | gateway `landlock` (best_effort) | Landlock confinement of workloads |
| `hardening.seccomp` | off, best_effort, required | best_effort | seccomp-bpf deny list |
| `hardening.seccomp_profile` | desktop, strict | desktop | which baseline |
| `hardening.cgroup` | off, best_effort, required | best_effort | cgroup placement and limits |

They are not in the runtime schema: changing them needs a new Computer. They are reported on
`GET /v1/computers/{id}` as before.

### Gateway configuration (not per Computer)

These are the gateway's own limits, read at start. They are the floor the per-Computer settings start
from, and they are not changed at runtime.

| name | default | what it bounds |
|---|---|---|
| `max_body_bytes` | 16 KiB | JSON bodies |
| `max_ws_frame_bytes`, `max_ws_message_bytes` | 64 KiB, 256 KiB | WebSocket sizes |
| `max_streams_per_tenant`, `max_streams_total` | 8, 128 | streams |
| `max_connections`, `max_connections_per_ip` | 1024, 64 | TCP |
| `rate_requests` | 30/s, burst 60 | ordinary requests per address |
| `rate_upgrades` | 2/s, burst 10 | WebSocket upgrades per address |
| `header_read_timeout_ms`, `body_read_timeout_ms` | 10 s, 5 s | slow clients |
| `reauth_interval_ms` | 1000 | how often a stream re-checks its token (revocation latency) |
| `max_token_ttl_secs` | 3600 | longest token lifetime a caller may ask for (default 900) |
| `max_computers`, `max_computers_per_tenant` | 32, 4 | Computers |
| `landlock` | best_effort | workload Landlock floor |
| `trusted_proxies`, `tenant_header`, `allowed_origins`, `allow_missing_origin` | loopback, `x-ptyktos-tenant`, none, false | who may talk to the gateway at all |

### Audit cadence (gateway configuration, `audit`)

| name | default | effect |
|---|---|---|
| `anchor_every_events` | 64 | a signed anchor after this many unanchored events |
| `anchor_interval_secs` | 30 | an anchor at least this often while events are pending |
| `anchor_on_transition` | true | an anchor after every control transition and token revocation |
| `fail_grace_secs` | 60 | a Computer whose audit cannot be persisted this long is closed |
| `on_tamper` | refuse | start behaviour for a suspect record |

Settings changes are audited as `settings_changed` events: the actor (`operator:<token id>` or
`control:<token id>`), the field names with old and new values, and the outcome. No token string and
no secret is ever in an event.

### Egress and warm pools

* **Egress**: the process tier shares the host network (it cannot deny egress). The container tier
  (`computer-oci`) denies all outbound traffic by default and allows one proxy address when configured
  (`EgressPolicy::{DenyAll, ViaProxy}`). Egress is not a runtime setting: it is part of the backend.
* **Warm pools**: there are none in this code base. Nothing here pre-starts Computers, so no setting
  for pool sizes exists.

## Viewports

### What a viewer sees

A viewer's view is `crop` (a rectangle of the screen, in screen pixels) → `scale` (10..=100 percent) →
`fit` (a box, never enlarging) → `rotation` (0/90/180/270, clockwise). It starts with the Computer's default
view (`viewport.default_view`), or with the parameters on its stream URL:

```text
wss://…/v1/computers/{id}/stream?token=…&crop=100,50,200,150&scale=50&rotate=90&fit=390x844
```

Each parameter is optional; a repeated or malformed one is refused with `400 bad_view` before the
upgrade, and a view that the policy forbids is `403 view_requests_disabled`. The server builds exactly that
framebuffer for that viewer. Other viewers of the same Computer are not affected.

A viewer may change its own view later with the in-band `ViewRequest` message (below), and an operator may
push one (`PATCH /v1/computers/{id}/viewers/{viewer}` with `{"view": {...}}`, or `{"view": null}` to give it
the default again). A viewer that has chosen its own view keeps it when the default changes.

The arithmetic is one type, `computer_display::ViewTransform`, used in both directions:
pixels go source → viewer by a box filter (the mean of each cell, rounded down); a pointer or touch
coordinate goes viewer → source by picking the middle of the cell it shows. Property tests
(`src/crates/computer-display/src/view.rs`) check that random crop, scale and rotation never produce a source
pixel outside the crop or the screen, that a click lands on the cell it was made on, that
rectangles map to covering rectangles, and that a render from only the needed source rectangle equals a
render from the whole screen.

### Resizing the screen

* **API**: `PATCH …/settings` with `display.width`/`height` (or `preset`, or `rotation`). Applied with
  RandR (`xrandr --fb` equivalent): the server is started at `display.max_width` x `max_height`
  and shrunk, so a resize never needs new framebuffer memory beyond that.
* **Viewer**: a noVNC `resizeSession` sends `SetDesktopSize`. It becomes the same settings change, made
  with the viewer's own token, so the scope, the policy, the lock, the rate limit and the audit all apply.
  The answer is ExtendedDesktopSize with a reason (1: this viewer asked, 2: another viewer, 0: the server)
  and a status (0 ok, 1 prohibited, 2 out of resources, 3 invalid layout). A viewer with a view cannot
  resize the screen (its framebuffer is not the screen).
* Resize requests arriving in a storm are coalesced (the newest wins while one is in flight) and
  rate-limited by the Computer's `resize_per_min`/`resize_burst`.
* The stream never shows a torn frame: a capture that straddles a geometry change (RandR notifies
  the frame source, which bumps an epoch) is discarded before it touches the client's shadow, and the
  client is told the new size first.

### noVNC

* `scaleViewport = true` shrinks the picture to the window (the server does not need to know the window).
  Use the `scale`/`fit` URL parameters to have the server send fewer pixels to a phone.
* `resizeSession = true` makes noVNC send `SetDesktopSize` when the window changes; the server answers as above.
  With `resizeSession` off, a phone should use `fit` and `scaleViewport` instead.
* For a locked screen, leave `resizeSession` off: the answer would be `status 1`.

### Mobile presets

`display.preset` sets width and height from a named size. An explicit `width` or `height` in the same
patch wins over the preset.

| preset | width x height | notes |
|---|---|---|
| `desktop-1080p` | 1920 x 1080 | |
| `desktop-1440p` | 2560 x 1440 | |
| `tablet` | 1180 x 820 | |
| `phone-portrait` | 390 x 844 | |
| `phone-landscape` | 844 x 390 | the same screen as phone-portrait, rotated |
| `custom` | any | "the width and height given" (names no size) |

`display.scale_percent` (write-only in the request) sets `display.dpi` to `96 x percent / 100` and is read back
as `display.scale_percent`. Scale is also what a HiDPI application wants; see the next section.

### HiDPI and AT-SPI bounds

* `display.dpi` writes `Xft.dpi` to the root window's `RESOURCE_MANAGER` (keeping every other line) and
  sets the physical size RandR reports. Applications that read `Xft.dpi` when they start pick it up;
  running ones may not.
* A workload started after the change gets, at a dpi other than 96: `GDK_SCALE` (rounded to an integer),
  `GDK_DPI_SCALE` (the fractional rest), `QT_SCALE_FACTOR`, `QT_AUTO_SCREEN_SCALE_FACTOR=0`,
  `QT_FONT_DPI` and `XCURSOR_SIZE`. At 96 nothing is added.
* **AT-SPI bounds are in framebuffer pixels.** `atspi-perception` reports element bounds in the X
  screen's pixels, not in logical points. A HiDPI scale therefore makes the same button a larger
  rectangle in the same screen, and a click at its centre still lands on it. Code that thinks in
  points must divide by `scale_percent / 100` itself. Tested in `computer-session/tests/local_display.rs`
  (the reported physical size gives the dpi back within two).

### The viewer's protocol (the RFB extension)

Standard RFB, plus these pseudo-encodings and messages. Each is negotiated by the client in SetEncodings.

| name | value | direction | meaning |
|---|---|---|---|
| ExtendedDesktopSize | -308 | server → client | the size, a reason and a status; sent once when the client lists it, and after every change |
| SetDesktopSize | message 251 | client → server | ask for a size: width, height, one screen at (0,0) of that size |
| ContinuousUpdates | -313 | both | message 150 (EnableContinuousUpdates) with a rectangle; the server answers the end of the mode with message 150 |
| `ENC_EXT` (`0x57 0x4E 0x01`) | 0x5457_4E01 | client lists it | enables the extension messages below; without it those messages end the connection |
| ViewRequest | ext 1, 18 bytes | client → server | a view: flags (crop, fit present), rotation, scale, crop, fit |
| Pointer (touch/pen) | ext 2, 14 bytes | client → server | kind (mouse, touch, pen), phase (down, move, up, cancel), contact id, x, y, pressure, buttons |

The authoritative layout is `src/crates/computer-display/src/ext.rs`. Encoders for both sides are there too.

### Touch as a future input path

The wire carries `PointerKind::{Mouse, Touch, Pen}`, and the sink trait has `touch(TouchEvent)`.
The default sink translation (`TouchToPointer`) makes the first finger the desktop pointer:
its down presses button 1, its moves drag, its up releases; a second finger while the first is down is
ignored; a cancel releases where the finger last was; a mouse passes through; a pen is a mouse whose
button 1 is held while it presses. XTEST has one pointer, so this is the honest mapping for
desktops. A future multi-touch sink overrides `InputSink::touch` and does not change the wire.
`input.touch = false` refuses both touch and pen messages.

## Measured costs

Measured on the shared 4-vCPU sandbox (load average 5 to 13 from other builds during the runs; an idle host
is faster). Release build for the rendering and the live-resize numbers. These are the numbers from the
tests named below, not estimates.

| what | how | result |
|---|---|---|
| RandR resize of a running Xvfb (2560x1600 maximum, 25 resizes) | `cargo test -p computer-display::x11 --test randr -- --nocapture` | mean 1.2 ms, worst 3.3 ms per `set_geometry` call (debug build) |
| settings PATCH that resizes, HTTP response time (10 steps, debug-free release build) | `cargo test --release -p computer-gateway --test viewport measure -- --include-ignored --nocapture` | median 2.6 ms, p90 9.8 ms, max 11.2 ms. No durable audit configured in this test, so no fsync is included |
| live resize, PATCH to the first correct frame at the new size, as a viewer decodes it | same test | median 33.5 ms, p90 42.7 ms, max 48.0 ms (includes the test client's own decode) |
| cropped and scaled view render, 1280x800 screen, per frame (release) | `cargo test --release -p computer-display --lib measure -- --include-ignored --nocapture` | 1:1 crop 640x400: 78 µs. Identity copy: 433 µs. 50 percent (box filter, 640x400 out): 4.3 ms. 25 percent turned (200x320 out): 2.7 ms. Phone fit 390x844 turned (390x624 out): 4.8 ms |

Reading the render numbers: a viewer served a crop at 1:1 costs almost nothing; a viewer served a
downscaled whole screen pays for reading every source pixel once (about 4 ms at this size). The box
filter is not SIMD and is not optimised; a separable filter or a SIMD path would help, and it is the first
thing to do if many scaled viewers share one Computer. Until then, a viewer that does not need the whole
screen should ask for a crop (it also sends fewer bytes).

Not measured yet: the cost of a scaled stream end to end (ZRLE bytes and frames per second for a scaled
viewer against the 1:1 one). Those are the numbers that matter for bandwidth on a phone and they are the
open item for this document.
