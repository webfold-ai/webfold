# Bot Identity mode — an honest, verifiable counterpart to Stealth mode

Status: design doc, not yet implemented. Companion to `src/stealth.rs` and
grounded in a real measured audit of that module (see
`webfold-bench:stealth/` on the `stealth-model` branch — that audit found
`stealth.rs`'s browser-impersonation attempt is currently broken in
multiple independent ways: a hard JS `SyntaxError` in the injected script,
a TLS cipher-string bug that makes curl refuse to even connect, and a
CDP `Runtime.evaluate` surface that isn't a real JS engine).

## Why this exists

`stealth.rs` tries to make webfold's traffic *look like* Chrome. That's one
legitimate strategy. The other legitimate strategy — the one Lightpanda
chose — is the opposite: never claim to be a browser you aren't, and make
that claim checkable. Both are real, current, in-production approaches;
neither is inherently more "correct." This doc specifies the second one as
a mode webfold doesn't currently have.

### What Lightpanda actually does, and why it's worth copying

Read directly from `/home/ctown/projects/lightpanda` source (not the
README's framing — the enforcement code):

- `Config.validateUserAgent` (`src/Config.zig:707-716`) rejects any
  user-agent value containing the case-insensitive substring `"mozilla"`,
  and separately rejects any non-printable character (defense against
  header-injection/smuggling via a crafted UA string).
- That single validator is called from **every** place a UA can be set:
  the `--user-agent` CLI flag, CDP's `Emulation.setUserAgentOverride`
  (`src/cdp/domains/emulation.zig:161`), and CDP's
  `Network.setExtraHTTPHeaders` (`src/cdp/domains/network.zig:125`, with a
  dedicated test at `:633-670` covering a colon-smuggling bypass attempt
  specifically). This is a maintained, iterated policy — git history shows
  five separate commits hardening it over time (`f0aacad5` add the flag,
  `f884b562`/`ae9b4d3f` tighten the rule, `920ae57f` extend it to CDP,
  `b957ad74` extend it to `setExtraHTTPHeaders` — explicitly "to make the
  CDP method consistent with all other forms of user-agent setting").
- The one place Lightpanda *does* emit the literal string `"Mozilla"` is
  `Navigator.zig:58`, for `navigator.appCodeName` — a legacy DOM property
  every real browser (including Chrome) hardcodes to `"Mozilla"` for
  historical compatibility reasons (`eb194627`, linked to MDN's own docs
  for that property). That's spec compliance, not impersonation — worth
  copying that distinction precisely rather than either omitting the
  legacy property or treating it as a loophole.
- `--obey-robots` respects `robots.txt` (opt-in flag, not default-on).

Net effect: Lightpanda is trivially identifiable by any site that looks
(UA string, Client Hints, `sec-ch-ua`), but *internally consistent* — it
never asserts something its own traffic then contradicts. Per the parity
audit above, this is a genuinely different risk profile than webfold's
current stealth.rs, whose UA claims Chrome while several other signals
either don't back that up or actively fail.

### What real websites/regulators can actually check today (2026)

Self-declaration (a UA string) is trivially spoofable by anyone, which is
exactly why it's *not sufficient by itself* for a bot-identity mode meant
to hold up for trust-and-safety purposes — a site has no way to know the
honest UA wasn't itself faked. As of this writing there's a real,
currently-shipping answer to that: **Web Bot Auth**
(`draft-ietf-webbotauth-httpsig-protocol`), built on RFC 9421 (HTTP
Message Signatures). The IETF Web Bot Auth working group adopted it as a
Standards Track document on 2026-09-01; it's backed by Cloudflare, Amazon,
Akamai, and OpenAI, and Cloudflare's Verified Bots Program has shipped
message-signature verification in production since mid-2025. Mechanism:

1. The operator generates an Ed25519 keypair and publishes the public key
   as a JWK at a well-known URI on a domain they control (e.g.
   `https://yourcompany.com/.well-known/http-message-signatures-directory`).
2. Every outbound request carries three headers: `Signature-Agent` (the
   operator's HTTPS origin — where to fetch the key directory),
   `Signature-Input` (key ID as a JWK thumbprint, signed component list,
   validity window), and `Signature` (the actual Ed25519 signature over
   those components).
3. A receiving site fetches the key directory once (cacheable), verifies
   the signature, and now has cryptographic — not merely asserted —
   confidence about which operator sent the request. Sources:
   [Cloudflare: forget IPs, use cryptography to verify bot traffic](https://blog.cloudflare.com/web-bot-auth/),
   [draft-ietf-webbotauth-httpsig-protocol-00](https://datatracker.ietf.org/doc/draft-ietf-webbotauth-httpsig-protocol/).

This is the "verifiable identity" layer Lightpanda itself does **not**
have (its honesty is enforcement-side only — the software refuses to lie,
but a site still has to trust that). Adding it is genuinely new work, not
just porting Lightpanda's pattern.

## Design

### Two modes, mutually exclusive

```rust
pub enum TrafficIdentity {
    /// Claims to be a real browser. Existing stealth.rs behavior.
    Stealth(StealthConfig),
    /// Never claims to be a browser. New.
    BotIdentity(BotIdentityConfig),
}
```

Mutually exclusive by construction, not just convention: a config that's
`BotIdentity` cannot also be `Stealth`. Claiming "I honestly identify as a
bot" while also running canvas/WebGL/TLS spoofing is a contradiction —
picking one is the point. `StealthConfig` stays exactly as-is (bugs and
all — those are tracked separately in the parity-plan audit); this is a
new, separate path, not a patch to it.

### `BotIdentityConfig` — three layers, each independently toggleable but all on by default

```rust
pub struct BotIdentityConfig {
    /// e.g. "MyCompanyBot/1.0". Validated: no "mozilla" (case-insensitive),
    /// printable-only. Operator contact URL is mandatory, not optional --
    /// see UaPolicy below.
    pub bot_name: String,
    pub operator_contact_url: String,   // e.g. "https://mycompany.com/bots"
    pub obey_robots: bool,              // default: true (Lightpanda defaults this OFF; we default it ON)
    pub signing: Option<WebBotAuthKey>, // None = UA-only, honest but unverifiable
}

pub struct WebBotAuthKey {
    pub keypair: Ed25519Keypair,
    pub key_directory_url: String, // operator's own https:// origin, well-known path
}
```

### UA construction and validation

Port `Config.validateUserAgent`'s exact rule set (case-insensitive
`"mozilla"` substring rejection + non-printable-character rejection) as
`webfold::identity::validate_bot_name`. Unlike Lightpanda, **require** an
operator contact URL and bake it into the constructed UA string:

```
MyCompanyBot/1.0 (+https://mycompany.com/bots)
```

This mirrors the actual convention search engines and AI crawlers already
use (Googlebot, GPTBot, ClaudeBot all publish a contact/info URL in their
UA) — enforced by construction here rather than left to the operator to
remember, since the whole point of this mode is auditability.

### robots.txt

Reuse `fetch.rs`'s existing `robots_cache`/`is_allowed_by_robots`
machinery (`fetch.rs:85-198`) — it's real and already wired, just
currently gated behind `rate_limit_ms > 0` (opt-in). In `BotIdentity` mode,
compliance is **mandatory**, not conditional on rate-limit config: a
`BotIdentityConfig` with `obey_robots: true` (the default) forces the
robots check regardless of `rate_limit_ms`. `obey_robots: false` stays
available for the (real, legitimate) case of an operator with an explicit
license/agreement with a site that supersedes robots.txt — but it's an
opt-out from a safe default, not the reverse.

### Web Bot Auth signing

New module, `src/webbotauth.rs`:

- Key generation / loading (Ed25519 via whatever crate the workspace
  standard-library directive prefers over ad hoc deps — check
  `transport`/`hashtrinity` for an existing Ed25519 primitive before
  reaching for a new one).
- `/.well-known/http-message-signatures-directory` JWKS response builder
  — this is server-side (something webfold's *operator* serves from their
  own domain, not something webfold-the-client does at request time), so
  this module needs both a signer (client-side, attaches headers to
  outbound requests) and a small directory-serving helper (for operators
  who don't already have a way to publish a JWKS at a well-known URI).
- Signer: builds `Signature-Agent`/`Signature-Input`/`Signature` per
  `draft-ietf-webbotauth-httpsig-protocol`, wired into `fetch.rs`'s
  request path alongside the existing header-construction logic
  (`fetch.rs:244-276` is the analogous insertion point used by the stealth
  header set today).

`signing: None` is a supported, honest configuration — UA + robots.txt
compliance without cryptographic proof. Some operators won't want to
manage keys; that's still strictly more verifiable than claiming to be
Chrome. `signing: Some(...)` is the full guarantee.

### What this mode does *not* do

- It does not make webfold's `fetch`/`headless` pipelines faster, more
  compatible, or more capable — it's an identity/compliance layer, not a
  rendering improvement.
- It is not a legal opinion. Honest self-identification and robots.txt
  compliance reduce — they do not eliminate — ToS/legal exposure; whether
  a given crawl is permitted still depends on the target site's terms,
  applicable law (CFAA-class statutes, EU equivalents), and what's done
  with the data. This mode makes a crawler's traffic auditable and
  intent-legible to a site operator; it doesn't grant permission.
- No reverse-DNS verification scheme (the Googlebot-style
  IP-to-hostname-and-back approach) — Web Bot Auth supersedes that
  approach for new integrations and doesn't require webfold to control a
  stable IP range the way reverse-DNS does.

## Open questions for implementation

1. Which Ed25519 crate/primitive is already vendored somewhere in the
   Ptyktos stack (transport? hashtrinity?) before adding a new dependency.
2. Whether `BotIdentityConfig` belongs on `BrowserConfig` (headless.rs,
   alongside `stealth: StealthConfig`) as a parallel field, an enum swap,
   or a separate top-level API entry point (`webfold identify <url>` as a
   new CLI subcommand distinct from `webfold fetch`/`webfold headless`).
3. Whether the JWKS-directory-serving helper belongs in webfold at all, or
   is out of scope (operators likely already have *a* way to serve a
   static file from their own domain; webfold's job may just be the
   signer, not the server).
