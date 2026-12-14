# THREAT-MODEL: the `webfold-view` browser engine

Status: committed threat model for the standalone `src/crates/webfold-view` crate (Orca item 422).
Every isolation finding (F1–F15) names the enforcing mechanism and the residual risk that remains;
a finding is not a claim that the risk is gone. Module paths below refer to
`src/crates/webfold-view/src/` (engine/CDP/CSS/layout/render/a11y/view/secrets/syscall/totp/webmcp)
and `src/crates/webfold-core/src/` (csp/dom/fetch/html_extract/lift/net_policy/substrate/wasm).

## 1. What is being protected

The engine executes attacker-supplied HTML, CSS, JavaScript and WebAssembly, and it drives the
network, the DOM, a renderer and a CDP server. The assets, in order of severity:

| Asset | Why it matters |
|---|---|
| The host's credentials and secrets | The process may hold keyring passwords, sealed secrets, profile cookies, API keys |
| The host filesystem and process | A script escape would mean arbitrary file or process access |
| The operator's network position | SSRF: reaching loopback, RFC 1918, link-local or cloud metadata from a crawler |
| Other origins' documents and cookies | Cross-origin reads would defeat the browser's core promise |
| Availability of the host | Inflation bombs, unbounded memory, deep nesting, endless loops |

The attacker is whoever wrote the page (untrusted content), and in a multi-tenant deployment
also another client (the hostile-caller case `net_policy` names). The user of the engine is not
assumed to vet the page.

## 2. Trust boundaries

1. **Page script ↔ host**: the JS interpreter (`lift`, `engine`, `substrate`) and the syscall table.
2. **Page ↔ network**: `fetch` + `net_policy` + `hop_guard`.
3. **Origin ↔ origin**: the engine's page table and the syscall probe's `blocked_origins`.
4. **Document ↔ host filesystem**: the document readers, the sandbox feature.
5. **Client ↔ CDP server**: the local TCP/WebSocket listener.
6. **Untrusted bytes ↔ parsers**: HTML, PDF, WASM, archives, images.

## 3. Isolation findings

Each finding is named, and says what enforces it now.

### F1 Destination authority: every hop, including hop 0

`src/net_policy.rs::classify` names why an address is refused; `src/fetch/hop_guard.rs::check_url`
decides from the committed per-hop policy, and every egress route runs it before its socket opens
(`src/fetch.rs`). There is no "the caller chose it" exemption at hop 0, and a redirect is a new hop
re-checked on its own. `tests/net_policy.rs::classify_agrees_with_the_committed_hop_guard` keeps
the naming layer from drifting into a second policy.
Residual: the policy is a decision table in one process; a caller that opens a socket without
`hop_guard` is the failure mode the doc comment warns about, so new egress code must be reviewed
against it.

### F2 Rebinding: resolve once, pin, refuse a different answer

`net_policy::authorize_with` resolves a name once and returns the address the socket must dial
(`AuthorizedHop::pin`); `connect_to` refuses any later resolution that does not contain the pin.
Residual: a hostile resolver can still lie to the first resolution (that is DNS's own trust
problem); the pin removes only the authorize-then-connect swap.

### F3 Credential scope: no cross-origin Authorization or Cookie

`net_policy::credential_scope` withholds `Authorization`, `Cookie` and siblings from a hop whose
origin differs from the origin the caller supplied them for; `authorize_from` refuses such a hop,
and `hop_head` strips them again so a caller that ignores the refusal cannot leak them.

### F4 Page-script network egress is not implemented yet

`src/syscall.rs::sys_fetch` returns a placeholder (`<fetch_result:url>`); there is no real fetch
behind the page-script `fetch`. This is a capability gap, not a hole: no page script reaches the
network through it today. When it is implemented it MUST route through F1-F3, never around them.

### F5 Origin isolation in the syscall probe

`src/syscall.rs::SyscallTable::probe` returns `Friction::Zone` for an origin in
`blocked_origins`, fuses local services (`console`, `log`, `storage`, `wasm`), zones
`fetch`/`xhr`/`websocket` cross-origin, and zones an unknown service (least privilege). Every
invoke is logged to the effect trace.
Residual, named deliberately: `about:blank`, `file://` and `localhost` origins are treated as
fusing, and the CORS decision for network services is a conservative placeholder (the comment
says so). A page that reaches a `file://` origin is trusted by this probe; the process boundary
(F9) is what limits the damage.

### F6 CSP: inline scripts are held to the policy

`src/csp.rs` parses `Content-Security-Policy` and checks an inline `<script>` element's nonce and
SHA-256 / SHA-384 / SHA-512 body digest (`hash_matches`, standard or URL-safe base64) against
`script-src-elem` / `script-src` / `default-src` (and inline event-handler attributes against
`script-src-attr` / `script-src` / `default-src`).
Residual: inline event-handler attributes do not evaluate hash sources (`'unsafe-hashes'` is not
implemented), `'strict-dynamic'` on external scripts does not propagate trust to dynamically
inserted children, and `eval` / `unsafe-eval` enforcement is not wired into the JS interpreter
path.

### F7 WebAssembly sandbox: bounded memory and table, loud refusals

`src/wasm.rs` is a hand-written MVP interpreter with a host memory ceiling of 256 pages
(16 MiB) applied at instantiate and at every `memory.grow`, and a bounded funcref table, so an
attacker-chosen `min` cannot exhaust the process. Unsupported features (SIMD, threads, reference
types beyond funcref, exceptions, tail calls, multi-memory, multi-value blocks) fail at decode or
execute time with a message, never silently.
Residual (open findings in `SECURITY.md`):
- WebAssembly execution has **no instruction budget / fuel limit**, so an infinite loop in a page
  WASM module can pin the executing thread until an external deadline intervenes.
- WebAssembly global handles are **not bound to a caller origin**.
- Host imports are `FnMut` callbacks supplied by the embedder; the capability a module gets is
  exactly what the embedder registers, so the import table is the boundary to review.

### F8 PDF inflation guard

`src/pdf_guard.rs` inflates every `/FlateDecode` stream into a counter (storing nothing) and
stops at a 256 MiB budget (`WEBFOLD_MAX_INFLATE_MB` overrides), so a 2 MB PDF cannot spend
gigabytes before a parser sees it.

### F9 Kernel sandbox (optional)

`src/sandbox/` uses Landlock when the `sandbox` feature is on: a restricted filesystem view for
processing untrusted documents. Off by default; with it off, the process's own uid is the
boundary.

### F10 CDP server and sibling listeners: loopback vs all-interface defaults, CDP no-ops

`webfold serve` binds `127.0.0.1:<port>` (`src/main.rs`, `src/cdp.rs::serve_with_profile`) and
speaks the Chrome DevTools Protocol over WebSocket. It is deliberately loopback-only, but any
local process that can reach the port can drive the browser with the engine's full authority
(cookies, profile, network).
Residual (open findings in `SECURITY.md`):
- There is no token or origin check on the CDP WebSocket; treat the port as a local-capability
  endpoint.
- CDP exposes a subset of browser operations and accepts some setup requests as no-ops; a
  successful protocol response is not evidence of isolation or of a requested security policy
  taking effect.
- The sibling FlareSolverr-compatible binary (`src/bin/flaresolverr.rs`) defaults to an
  unauthenticated all-interface listener (`0.0.0.0`); keep it behind a controlled interface.

### F11 Profile and cookie secrets

`src/profile.rs` keeps a locked, atomic profile and seals its cookie store with kleis when a seed
is configured. The cookie-store import (`src/cookie_import/`) reads a *copy* of a browser's
database and never writes the live file; encrypted values need a caller-supplied key or the
platform keyring, and a missing key is a named error, not a silent empty value.

### F12 Parser and allocation bounds: depth, payload and open expansion paths

The extraction path refuses a document nested deeper than its bound instead of truncating
(`html_extract::ExtractionBounds`, surfaced by the CLI as exit code 3), and the DOM arena is
bounded.
Residual (open findings in `SECURITY.md`):
- The 64 KiB substrate buffer is not a process-memory cap: DOM, strings, parser stacks, caches
  and external helpers require independent limits.
- HTTP input, renderer output, and several document-expansion paths still lack complete
  allocation bounds; bounds are per-document and a corpus of many documents is bounded only by
  the caller.

### F13 Coroutines: the page's own frames only

`corosensei` switches stacks for a generator or async function inside the page-script
interpreter (`src/cdp/pw/coro.rs`). The stack being switched to belongs to the same page's
interpreter call, not to another page or origin; there is no cross-page stack sharing.

### F14 The renderer reads no host fonts

`render::render_page` uses the twelve embedded Liberation faces (`bundled-fonts`); without the
feature it returns `RenderError::FontsUnavailable`. A page cannot make the renderer read host
font files.

### F15 Cross-origin navigation state retention and origin-block coverage (open gap)

Trust boundary 3 (origin ↔ origin). Open finding recorded in `SECURITY.md`:
- The current navigation path retains page storage and runtime state across origin changes rather
  than partitioning or resetting storage per origin.
- Origin-block rules (`blocked_origins` in F5) do not guard every native navigation call.
No enforcing mechanism closes this yet; do not rely on a single engine session to isolate two
mutually untrusted origins.

## 4. What is out of scope here

- Side channels (timing, cache) between origins: not modelled.
- A compromised dependency (supply chain): addressed by `deny.toml`, the lockfile and the SBOM,
  not by this model.
- A malicious *host* application embedding the engine: the host is trusted; the page is not.

## 5. Review rule

A change that adds an egress path, a syscall service, a host import, a CDP method that touches
the profile or files, or a new parser MUST say which finding it changes, and update this file in
the same PR. A finding with no enforcing mechanism is a gap, and must be written as one.
