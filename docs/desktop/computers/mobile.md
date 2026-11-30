# Mobile Computers (Android first, iOS later)

> **Crate names.** This document was written when the mobile code was spread over `input-gate`, `computer-mobile-core`, `mobile-perception`, `mobile-action`, `mobile-tools`, `computer-adb` and `computer-scrcpy`. They are now `computer-takeover::input` and `computer-mobile` (modules `perception`, `action`, `tools`, `adb`, `scrcpy`); see the crate map in [`../README.md`](../README.md).


This is the design of the touch-device kind of Computer, what is built and how it was tested, what
each later phase needs, and what is out of scope. Status labels follow `README.md`:

* **enforced+tested**: the code does it and a test fails if it stops.
* **enforced-untested**: the code does it; no test pins it.
* **documented-only**: not done; this document says what would do it.
* **NOT RUN**: a gated test or procedure exists and has not been run on this host.

Everything that is "tested" here runs against a **simulated phone** (`computer-android::fake`) or
against **strict fake servers** that speak the adb smart-socket protocol and the scrcpy 3.3 control
protocol (`computer-adb::fake`, `computer-scrcpy::fake`). No emulator, no SDK system image, no
real device, no KVM was available on the build host. Nothing below is verified against Android.

## Decisions

Decided, with the reason. Deviations need a documented reason here.

**D1. Kind and profile.** A Computer has a `kind` (`desktop`, `android`, `ios`) and, for a mobile
kind, a `profile` preset (`pixel-6`, `pixel-7`, `small-phone`, `pixel-tablet`; `computer-mobile-core`
`PROFILES`). The preset fixes width, height, density and the orientation lock. Callers never supply a
program or arguments for a mobile Computer. A mobile Computer runs APKs, installed **by digest** from
the platform's store, never by path. The gateway refuses `workload`, `width` and `height` on a mobile
create (`400 invalid_spec`), and refuses `profile` on a desktop (`400 invalid_profile`). `ios` is in
the vocabulary and refused (`400 invalid_kind`) until the Mac host agent exists (D6/D7).

**D2. Reuse of the Computer seam.** `ComputerBackend` and `Instance` are unchanged in shape. They gain
defaulted methods (the precedent is `a11y_address()`): `touch_sink()`, `device_ctl()`, `perception()`,
`vm_guest()`, all `None`/`false` for a desktop. `x11_addr()` is `None` for a mobile device, so no
X11 actuator can be attached to it. `computer-session` routes a Computer whose backend returns a touch
sink through a fenced touch lane instead of a pointer sink; a mobile Computer therefore has no unfenced
input path at all.

**D3. No shell from callers.** Every device command is a variant of `computer_adb::AdbCmd`, a closed
enum. Its values are validated types (`PackageName`, `Rotation`, `SafeArg` drawn from
`[A-Za-z0-9._:/@=-]`, integer ranges). Free data never becomes an argument: a URL is base64 on the
command's stdin and is decoded by one fixed script; an APK and the helper jars are streamed as bytes.
`AdbCmd::parse_service` is the inverse of the encoder and accepts only its canonical image, so the
fake adb server refuses anything else. Free text is injected as scrcpy `INJECT_TEXT` bytes, never by
`input text`. tapflow's `open-url` builds a shell string from the URL; this stack does not inherit
that (see the injection corpus below).

**D4. Takeover applies exactly as for XTEST.** Touch shares the Computer's one lock, one arbiter and
one epoch. The decision to inject and the frame are atomic under the lock. A `view` token never
injects. Device operations are gated by the same arbiter and audited in the same hash chain. The
`control` token may touch, press navigation keys, and rotate while it holds the takeover. Install,
open-URL, clear-state and the network toggle are gated and audited too. Audit detail is typed: an
install records the APK digest; a URL records scheme and host only (never the query or text); a
network toggle records whether the device confirmed it.

**D5. Not built from tapflow.** tapflow's accounts, personal access tokens, relay, build pipeline,
recordings and dashboard are platform parts that this stack has already, or does not want.

**D6/D7. Hosting tiers (documentation only).** See "Tiers" below. The hosted multi-tenant Android
tier is AOSP or Cuttlefish built from source on KVM hosts. The Google SDK emulator and its system
images are for development, CI and single-tenant use (their licence does not cover a hosted service).
iOS is a Mac host agent outside our isolation boundary, tier `remote-host`.

## What is built

| Crate | What it is | Status |
|---|---|---|
| `computer-takeover::input` (was `input-gate`) | `InputGate` (moved from `x11-action`, re-exported there), `TouchFrame`, `TouchSink`, `InputOutcome`, and `TouchFence`, which cancels a gesture when its grant ends | enforced+tested |
| `computer-mobile-core` | kinds, profiles, rotation, display conversion, the key table, typed device operations and their audit kinds, the tree schema and selectors, the gesture builder | enforced+tested |
| `computer-adb` | the closed command vocabulary, the canonical parser, base64, a smart-socket client, a strict fake adb server, a `/bin/sh` check of every rendering | enforced+tested against the fake server |
| `computer-scrcpy` | scrcpy **3.3** launch options (pinned, typed), control messages (keycode 14 B, touch 32 B, text, reset video), the video handshake and frame-meta demuxer, `ScrcpyTouchSink`, a strict fake scrcpy server | enforced+tested against the fake; **not verified against a real scrcpy server** |
| `mobile-perception` | a bounded uiautomator XML parser with tapflow's rules ported, a per-device serialised dump source, the `TreeDump` helper source and its build script | enforced+tested on fixtures; the helper jar is **not built** here (no `d8`) |
| `mobile-action` | the agent face: tap, long-press, swipe, scroll, drag, pinch, keys and text as timed frames, each through the gate; the first refusal ends the gesture | enforced+tested |
| `mobile-tools` | `get_ui_tree`, `find_elements`, `tap_element` (refuses to tap when the selector is ambiguous), `wait_for` | enforced+tested |
| `computer-android` | `AndroidBackend` over a `DeviceDriver`; `FakeDriver` (simulated phone with a protocol checker); `AdbDeviceDriver` (any device adb reaches); `RouteByKind` | fake: enforced+tested. adb driver: tested against the fake servers only; real device **NOT RUN** |
| `computer-session` (additive) | `ComputerSpec.kind/profile`, the defaulted `Instance` methods, the touch lane, `human_touch`, `agent_device_op`, `human_device_op`, `ui_tree` | enforced+tested |
| `computer-takeover` (additive) | five device notes: `device_rotated`, `app_installed`, `url_opened`, `state_cleared`, `network_set`; they never change state or epoch | enforced+tested |
| `computer-gateway` (additive) | create by kind and profile; `GET …/tree`; `PATCH …/display`; the `touch.v1` WebSocket sub-protocol; `vm_guest` in status | enforced+tested end to end on the fake phone |

Gateway surface (additive; the existing contracts are unchanged):

* `POST /v1/computers` takes `kind` and `profile`.
* `GET /v1/computers/{id}/tree` (`view`, `control` or `agent`): the screen as nodes. A failed read is
  an error (`502 tree_unreadable`, `503 not_booted`, `504 tree_timeout`), never an empty tree.
* `PATCH /v1/computers/{id}/display` with `{"rotation": 0..3}` (`control` holding the takeover, or
  `agent` with its epoch). Audited as `device_rotated`, read back from the device, and the frame
  follows (RFB DesktopSize).
* `GET /v1/computers/{id}/stream` with `Sec-WebSocket-Protocol: touch.v1`. Same token, Origin,
  limits and re-authentication as the pixel stream. A `view` token's frames are acknowledged
  `view_only` and never injected. Frame format and ack codes are in the module documentation of
  `src/crates/computer-gateway/src/mobile.rs`.

## The control inventory

| Control | Status | Evidence |
|---|---|---|
| A tap from the agent reaches the device as a touch | enforced+tested | `the_agent_taps_a_button_found_in_the_tree`, `the_agent_taps_over_scrcpy_with_the_live_screen_size` |
| A takeover mid-swipe leaves the device with `Cancel` and no later frame | enforced+tested | `a_takeover_in_the_middle_of_a_swipe_cancels_it_on_the_device`, the gateway test |
| A takeover with the agent silent still releases the finger | enforced+tested | `a_takeover_with_no_further_agent_frames_still_releases_the_finger` |
| Every way a holder can lose control releases their fingers (handback, revoke, force-revoke, suspend, close, expiry) | enforced+tested | `every_way_a_holder_can_lose_control_releases_their_finger` |
| A `view` token never injects touch, keys, pointer or device operations | enforced+tested | `a_view_token_never_injects…`, gateway `view_only` ack |
| A control token without a takeover is refused | enforced+tested | the gateway test, step 2 |
| 300 random sequences of agent and human frames, takeovers, handbacks, revocations, suspensions and timeouts keep the device clean and the arbiter honest | enforced+tested | `computer-android/tests/model.rs` |
| 300 random sequences against the fence alone | enforced+tested | `computer-takeover/tests/fence_model.rs` |
| A stuck key is released on every transition away from the holder | enforced+tested | `the_rfb_pointer_and_keys…`; `release_all` in the scrcpy sink |
| Rotation is gated, audited, read back, and cancels fingers down first | enforced+tested | `rotation_is_gated_audited…`, gateway test |
| Install, open-URL, clear-state, network: gated, audited, no secrets in the audit | enforced+tested | `install_url_clear_and_network…` |
| A network toggle the device does not confirm is `unconfirmed`, never success | enforced+tested | `a_network_toggle_the_device_does_not_confirm…`, the adb driver test |
| No shell string reaches a device from caller input | enforced+tested against the fake server and a real `/bin/sh` with stub programs | `computer-adb/tests/injection.rs` |
| An unknown command or a non-canonical service is refused by the fake server | enforced+tested | `the_strict_server_runs_nothing_outside_the_vocabulary` |
| The tree never returns empty in place of a failure | enforced+tested | `output_that_is_not_a_hierarchy…`, `the_tree_comes_from_uiautomator…` |
| A password field's text never leaves the device layer | enforced+tested | `a_password_fields_text_is_never_returned`, the gateway test |
| A hostile dump (too many nodes, too large, huge text) is bounded | enforced+tested | `hostile_dumps_are_bounded` |
| A display rotated by someone else is seen in the frame size | enforced-untested (the fake changes size on rotate only) | `frame_source` reads the size from the frame |
| Real Android accepts the control messages as documented | **NOT RUN** | `real_device.rs` (gated) |
| Real scrcpy 3.3 server handshake and layouts | **NOT RUN** | none; layouts follow the protocol and tapflow's use of it |
| `uiautomator dump` and `TreeDump` on a real screen | **NOT RUN** | none |
| A noVNC viewer in Chromium shows the phone and sends touch.v1 | documented-only | the viewer wrapper is browser code and lives outside this repository (`viewer.md`) |
| The MCP server offers the four mobile tools | documented-only | see "Shared-file changes" |

## Tiers

| Tier | Isolation | Status | What it needs |
|---|---|---|---|
| `fake-device` | in-process simulation | built, tests | nothing |
| `container` with `vm_guest: true` | Android emulator (AOSP) in an OCI container, `/dev/kvm` passed through; emulator gRPC frames and input | documented-only (P3) | a KVM host, the AOSP emulator build, the AOSP `emulator_controller.proto` (Apache-2.0, to be taken from its source with its notice) |
| `micro-vm` | Cuttlefish or crosvm guest, the tier `computer-microvm` already jails | documented-only (P4) | KVM, a Cuttlefish build from source, the existing jailer |
| `remote-device` | a physical device behind an outbound host agent, dedicated per tenant, wiped on release | documented-only (P2 for the adb path; the wipe step is not built) | the devices, a host agent, a wipe procedure |
| `remote-host` | an iOS Simulator or device on a Mac host agent, outside the isolation boundary | documented-only (P5) | a Mac, the host agent, a legal review of the iOS licence terms |
| `redroid` | Android in a privileged container with binder | **refused**: it needs privileged containers, which breaks the OCI hardening; only a trusted single-tenant host could use it | - |

## Phases and what each needs

**P0 (done, this document).** The design, the seams, the fake.

**P1 (done).** Everything in "What is built", on the simulated phone and strict fake servers.

**P2. A real device or emulator through adb.** Needs: an adb server of a pinned version, a device or
an emulator the adb server can see, the pinned scrcpy 3.3 server jar (the platform fetches the
upstream release and pins its SHA-256), and optionally the `TreeDump` jar built with `d8`
(`crates/mobile-perception/scripts/build-uidump.sh`). Run `cargo test -p computer-android --test
real_device` with `TC_REAL_ADB_SERVER`, `TC_REAL_ADB_SERIAL` and `TC_REAL_SCRCPY_JAR` set. It would
prove: the boot sequence, `screencap` framing, scrcpy's control socket accepting our messages, the
display conversion after rotation, `uiautomator` on a live screen. It must be run on a disposable
emulator first, never on a maintainer's phone. Status: **NOT RUN**.

**P3. An emulator in a KVM container.** Needs: `/dev/kvm` in the container, the AOSP emulator and a
system image in the image (not the Google-hosted images for a hosted service), `emulator_controller.proto`
from the AOSP tree with its Apache-2.0 notice, a tonic client, and an `EmulatorGrpcFrames` source. The
RFB encoding for H.264 (encoding 50, which noVNC 1.7.0 decodes) needs an `EncodedFrameSource`; scrcpy's video
socket is the other frame source. The container must report `tier: "container"` and `vm_guest: true`,
and the OCI hardening tests must keep passing with a device inside. Status: documented-only.

**P4. A micro-VM tier.** Needs: KVM, a Cuttlefish (or crosvm) build from source, the guest's
virtual devices, and the existing `computer-microvm` jailer and vsock protocol. The guest reports its
own isolation through the existing guest agent. Status: documented-only. Hosted multi-tenant Android
belongs here (D6).

**P5. iOS.** Needs: a Mac host agent (outside our isolation boundary, tier `remote-host`), the iOS
Simulator or a registered device, and a licence review. The vocabulary already has `ios`. The
iOS code of tapflow is **not** used (its licence and origin are not ours to take; see
"Provenance"). Status: documented-only.

## Risks

* **The control messages are not verified against a real server.** A scrcpy version mismatch is a
  hard error at the server (`3.3` is pinned in the argument list), but a layout error would show only
  on a device. P2 is the mitigation.
* **`screencap` is slow.** It is a frame per call, through adb. Measured numbers do not exist. The
  H.264 path (P3, or scrcpy video) is the answer for interactive use.
* **Power and network state can leak between tenants** on a shared emulator. The adb driver resets
  what it changes on destroy (size, density, Wi-Fi, data), but a shared device is not a tenant
  boundary: only a per-tenant device or an isolated emulator is (D6/D7).
* **`uiautomator dump` cannot read some secure screens** (banking, DRM). The tree says so by
  failing; it never returns a guess.
* **A hostile app can produce a hostile dump** (a huge view tree, long text). The parser bounds nodes
  (20 000), bytes (8 MiB) and text (1 024 characters) and refuses rather than truncates.
* **Typed text reaches the app verbatim.** The fence controls who types, not what; a password typed by
  a human is in the stream exactly as typed, as with the pixel stream today.
* **The fake phone can diverge from Android.** Its widgets, dump format and key handling are ours.
  Every test on it proves the protocol and the gate, not the app behaviour of a real device.
* **The shared target directory is racing** while several builders run cargo at once (see the
  coordinator's note). A stale `computer-takeover` artifact produced false compile errors during
  this work; touching the sources cleared it.

## Provenance and licences

tapflow (https://github.com/jo-duchan/tapflow, commit `b701b84`) is MIT, "Copyright (c) 2026 tapflow
contributors". Taken, with provenance headers in the files:

* the navigation-button table (`AndroidTouchHelper.ts` `BUTTON_KEY_MAP`) → `computer-mobile-core/src/keys.rs`
* the uiautomator parsing rules (`uiTree.ts`) → `mobile-perception/src/dump.rs`, re-implemented
* `TreeDump.java` → `mobile-perception/uidump/src/dev/tapflow/uidump/TreeDump.java`, verbatim body
* `scripts/build-uidump.sh` → adapted in `mobile-perception/scripts/`
* the scrcpy control layouts were cross-checked against `ScrcpyControl.ts`; no code was copied

The MIT text is in `docs/third-party/tapflow-MIT.txt`, with the list above.

Not taken: scrcpy-server (Apache-2.0), `emulator_controller.proto` (Apache-2.0), anything from
baguette (Apache-2.0) or simslim (MIT, other owner), and everything under `packages/ios-agent`. The
tapflow sources were fetched into a scratch directory, read, and deleted; nothing from them is run.

Dependencies added: `quick-xml` 0.41 (MIT), `sha2` (MIT/Apache), and the workspace crates. `cargo deny
check licenses bans sources` passes. `cargo deny` advisories were **not** run (needs the advisory
database; no network from this host for it).

`TreeDump.jar` and the scrcpy jar are **not** committed. The jar is built from source by the script
(needs a JDK, `d8`, and an Android platform jar). Only `javac` was available here; the source was
compiled against stub Android classes to check it parses and links (both were removed afterwards).

## Testing summary

Run on this host with `cargo test` (counts from the runs):

* `input-gate`: 12 unit, 2 model (300 random sequences each for the fence alone and for the device
  protocol).
* `computer-mobile-core`: 24 unit.
* `mobile-perception`: 17 parser (including the password, bounds, entity and hostile-input cases) and
  6 source (serialisation, fallback, helper preference).
* `computer-adb`: 10 unit, 10 client, 9 injection corpus (hostile construction, a shell tokenizer, a
  real `/bin/sh` with stub programs, mutation of every valid service, hostile raw requests).
* `computer-scrcpy`: 20 unit, 5 session (fake server).
* `mobile-action`: 9 unit. `mobile-tools`: 5 unit.
* `computer-android`: 16 computer-level, 1 model (300 random sequences over a whole Computer),
  8 adb-driver, 1 routing; 1 gated real-device test **NOT RUN**.
* `computer-gateway`: `mobile_e2e` 2 (creation refusals; the full end-to-end run). The full existing
  gateway suite passes.
* `computer-takeover`: 48 (including the device-note tests). `computer-session`: all pass.

Mutation checks (each change applied alone, the named tests run, the file restored and verified
against `HEAD`):

| Mutant | Failing tests |
|---|---|
| fence: a permit under another epoch no longer cancels | 2 (the unit test and the 300-sequence model) |
| lane: the stale-epoch cancel is a no-op | 2 (the takeover-with-silent-agent test and the 300-sequence Computer model) |
| `SafeArg` accepts `;` and `$` | 4 (construction, the rendering check, the real-shell check, the hostile-text check) |
| `parse_service` accepts a non-canonical service | 1 (the strict-server test) |
| a view token may touch | 2 (the view-token test and the Computer model) |
| rotation leaves fingers down | 1 (the rotation test) |

The gateway, touch and fence tests run against a simulated phone, so the mutation results say what the
code enforces, not what Android does with it.

Not run: the noVNC-in-Chromium check (optional; Chromium is at `/opt/pw-browsers`, but no time or
disk was left for the browser harness), `cargo deny` advisories, the gated real-device test.

## Shared-file changes (for a clean merge)

* `Cargo.toml` (workspace): members added (`input-gate`, `computer-mobile-core`, `mobile-perception`,
  `mobile-action`, `mobile-tools`, `computer-android`, `computer-adb`, `computer-scrcpy`); workspace
  dependency lines added for those crates.
* `Cargo.lock`: regenerated.
* `crates/x11-action`: `InputGate` moved to `input-gate` and re-exported; `input-gate` dependency added.
* `src/crates/computer-takeover`: five device-note ops (`DeviceRotated`, `AppInstalled`, `UrlOpened`,
  `StateCleared`, `NetworkSet`), `record_device_event`, the transition table and the tests.
* `src/crates/computer-session`: `ComputerSpec.kind/profile`, `Instance` defaulted methods
  (`touch_sink`, `device_ctl`, `perception`, `vm_guest`), `Computer` gains `kind`, `profile`,
  `vm_guest`, `human_touch`, `human_device_op`, `agent_device_op`, `ui_tree`; new `lane.rs` and
  `computer_touch.rs`. The existing settings/viewport work (`settings.rs`, `viewport.rs`) is not
  touched. Every `ComputerSpec` literal in the workspace compiles with the new fields
  (`cargo clippy --workspace --all-targets`); both default to `DeviceKind::Desktop` and `profile: None`.
* `src/crates/computer-gateway`: `app.rs` (routes `tree` and `display`; `kind`/`profile` on create; `kind`,
  `profile`, `vm_guest` in status; `respond`, `authn`, `read_json` made `pub(crate)`), `stream.rs`
  (the `touch.v1` branch in `on_upgrade`; `binary` is unchanged), `lib.rs` (`pub mod mobile`), new
  `mobile.rs`, `Cargo.toml` dependencies. A gateway config that selects a backend needs one line:
  `RouteByKind::new(<desktop backend>, AndroidBackend::new(driver))` wherever the gateway builds its
  `ComputerManager` (not done: `main.rs` belongs to the audit/backend builder).
* `mcp-server`: **not changed** (owned by the AT-SPI builder). The four mobile tools in
  `crates/mobile-tools` are ready to be offered from it: `Toolbox::for_device` would hold a
  `Device` and dispatch `mobile_tools::call` for the four names in `mobile_tools::TOOLS`.
* `docs/desktop/computers/README.md`: a crate row and threat-model rows `MOB-n` (see the README).

## Commit map

Commits on `claude/c2-mobile` (oldest first): `528ad14` input-gate; `98fd064` computer-mobile-core;
`97047c4` session/perception/takeover; `3333e58` android and mobile-action; `889b0b2` adb;
`3581e01` scrcpy; `00541c1` adb driver; `9b29c04` gateway; `9d54200` gateway end to end and
`RouteByKind`; `0516c15` mobile-tools; a gateway test fix; `191d791` vm_guest placement; `28ea630` gated
real-device test.
