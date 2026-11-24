# login-mfa

`webfold login`, TOTP and persisted profiles against a local fixture site. Rust port of the former `run.sh`, `generic.sh`,
`limits.sh`, `profile.sh` and `fixture.py` (all deleted; see "Parity").

```
cargo build --release -p login-mfa
WEBFOLD_BIN=.../webfold WEBFOLD_MCP=.../webfold-mcp target/release/login-mfa [lane] [generic] [limits] [profile]
```

No argument runs all four scenarios, each with its own fixture instance, kleis store and seed. Needs a webfold built with the
`secrets` feature (default), and `node` for the `lane` and `profile` scenarios. Ports are ephemeral. `PUPPETEER` can name a
`node_modules` containing `puppeteer-core` (default `../../../../webfold/compat/node_modules` relative to this directory).
Exit 1 if any check fails.

* **fixture** (`src/fixture.rs`): password -> `/mfa` -> six-digit code -> `/account`, plus the differently shaped sites `/b`..`/j`
  (identifier-first, SMS code, cross-origin phish redirect, script-only XHR/fetch sign-in, check_url, session-less "sign in"). Its
  TOTP check is an independent RFC 6238 implementation, so a pass means webfold's generator and an unrelated one agree.
* **lane** (8 checks): unmodified `puppeteer-core` drives webfold's CDP server through wrong password, wrong code, then a TOTP from
  kleis (`webfold totp`). **`lane.mjs` stays JavaScript on purpose**: the point is to exercise the real Puppeteer client; the
  Rust crate owns the fixture, process orchestration, kleis setup and every assertion beyond the client's own step results.
* **generic**: `webfold login` on sites `a`..`e` with no per-site configuration (TOTP page, identifier-first, SMS challenge stops
  and types nothing, cross-origin redirect refused, wrong password), no secret in any output, `--profile` keeps the session cookie,
  and the trap counters (`phish_posts`, `sms_codes`) stay 0.
* **limits**: `/f` and `/g` (script-only sign-in) are a **known gap** reported as XFAIL and turn into a FAIL if they ever pass;
  `check_url` pass/fail evidence (`/i`, `/j`, `jnocheck`); `/h` SMS challenge then code through one long-lived `webfold-mcp`.
* **profile**: log in on a profile, a second process is refused ("already in use"), the file is sealed at rest, kill -9 and restart
  on the same profile is still signed in, a no-profile control is signed out, a wrong seed is refused.

## Parity (2026-11-04, webfold 150.0.7871.49 release build)

Originals run first, then the port:

| Scenario | Original | Rust port |
|---|---|---|
| lane | 8/8 steps | 8/8 steps |
| generic | 5 expects + profile cookie + trap counters, all PASS (`== generic login OK ==`) | same 5 + cookie + 2 trap checks, all PASS |
| limits | 2 XFAIL, i, j, jnocheck, jnocheck evidence, 3 MCP steps, all PASS | same 9, all PASS |
| profile | steps 1-6 PASS | steps 1-6 PASS |

Total for the port: 49 checks, 0 failed (the lane runs twice more inside `profile`, steps 1/4/5). Negative control: with
`WEBFOLD_BIN=/bin/true` the generic scenario reports FAIL for a-e and the profile cookie. The recorded `8 of 8` in
`bench/docs/verification-2026-11-03` is the lane scenario.

## Not covered

No site with a real CAPTCHA, WebAuthn, or a script-only sign-in (`/f`, `/g` are the documented gap). The fixture's HTTP server is
minimal (one request per connection). Scenario outputs differ in wording from the shell versions, not in what is checked. Note that the
XFAIL checks count as passes whenever webfold does not authenticate those pages, including when `login` crashes.
