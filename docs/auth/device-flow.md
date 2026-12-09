# Signing local software in to the platform (OAuth 2.0 device grant)

Local Webfold software (telos, conduit, peregrine, the `webfold` CLI) never lets the platform reach into the machine. It
signs IN to the platform, like `claude login` or `codex login`, and then PUSHES only what its user chooses.

```
 terminal (webfold auth login)        browser (the person)             auth.webfold.ai (Hydra+Kratos+bridge)      API
 ─────────────────────────────        ────────────────────             ─────────────────────────────────────      ───
 POST /oauth2/device/auth ───────────────────────────────────────────▶ device_code, user_code, verification_uri
 prints URL + code, opens browser ─▶  GET /oauth2/device/verify?user_code=…
                                      ◀─ 302 /device?device_challenge=…  (bridge; needs a Kratos session)
                                      types/confirms the code ────────▶ Hydra accepts the user code
                                      /login (Kratos session) → /consent: names "Webfold CLI" and the scopes,
                                      Allow / Deny ────────────────────▶ /device/done
 POST /oauth2/token (device_code) every 5 s: authorization_pending … ──▶ access (JWT, 15 min) + refresh + id token
 stores tokens (keyring, else kleis-sealed, else 0600 file) ·  POST /v1/devices (register) ─────────────────────────────▶ device dev_n
 later: webfold push usage|sessions (dry run first) ─────────────────────────────────────────────────────────────▶ /v1/devices/:id/…
```

## Commands

| Command | Does |
|---|---|
| `webfold auth login [--no-browser] [--issuer URL]` | requests a code, prints the URL and code (and opens the browser when it can), polls until approved, stores the tokens |
| `webfold auth logout` | revokes the refresh token at the issuer, removes the stored secret (keyring or kleis entry) and deletes the local `auth.json` |
| `webfold auth whoami [--json]` | who the stored sign-in is (`/userinfo`); never a token |
| `webfold auth status [--json]` | signed in or not, scope, seconds until the access token expires; never a token |
| `webfold sync on\|off\|status` | push opt-in: `on` allows `webfold push --send`, `off` (the default) refuses it, `status` prints the switch, the API and the registered device id |
| `webfold push usage\|sessions --from FILE [--since YYYY-MM-DD] [--send]` | without `--send` a dry run that prints exactly the JSON that would be sent; `--send` needs `sync on` and a prior login. The first push registers the device (`POST /v1/devices`) and stores its id |
| `webfold_auth::bearer()` | for telos-hook, conduit and peregrine: a current access token, refreshed under a cross-process lock when it is within 60 s of expiry |

(`webfold login <credential>` is the older, unrelated website-credential login.)

To start a sign-in: `webfold auth login --issuer https://auth.webfold.ai` (the issuer is the default). It prints a URL like
`https://auth.webfold.ai/oauth2/device/verify?user_code=XXXXXXXX` and an 8-character code; approve them at
`https://auth.webfold.ai/device`, where the consent screen names Webfold CLI and lists the scopes below. The command polls
until the code is approved (or expires) and finishes by itself. `--help` (or `-h`) after any subcommand below prints its
usage and does nothing else.

## Endpoints (issuer `https://auth.webfold.ai`, Hydra v26.2.0)

| Endpoint | Used for |
|---|---|
| `POST /oauth2/device/auth` | `client_id=webfold-cli`, `scope`, `audience=webfold-api` → `device_code`, `user_code` (8 chars, no 0/O/1/I), `verification_uri`, `verification_uri_complete`, `expires_in` 600, `interval` 5 |
| `GET /device`, `POST /device`, `GET /device/done` | the bridge pages: code entry (needs a Kratos session), success |
| `/login`, `/consent` | the normal sign-in and the consent screen that lists what the client may do |
| `POST /oauth2/token` | `grant_type=urn:ietf:params:oauth:grant-type:device_code`, then `refresh_token` |
| `POST /oauth2/revoke` | logout (public client: `client_id` + the refresh token) |
| `GET /userinfo` | whoami |
| `POST /v1/devices` and the rest of `/v1/devices*` | the platform's device registry; see `docs/openapi.yaml` in webfold-saas-api |

## Client and scopes

`webfold-cli` is a public client: no secret, no redirect URIs, grants `device_code` and `refresh_token`, access tokens are
JWTs of 15 minutes (verified offline by the API against the issuer's JWKS, audience `webfold-api`), refresh tokens last 90 days.

| Scope | Lets the device |
|---|---|
| `openid` | prove who signed in |
| `offline_access` | stay signed in (refresh token) |
| `webfold:device` | register itself and appear in the account's devices |
| `webfold:device.usage` | push usage counts: requests, tokens, cost per day, agent and model. No prompts, no file content |
| `webfold:device.sessions` | push session metadata and checkpoint labels. Content only if the user turned on content sync for that device |

## Token storage

Three backends behind one `Store`, best first:

1. **OS keyring** (macOS Keychain, Windows Credential Manager, Linux Secret Service): the tokens never touch the disk. It is
   the `keyring` feature, on by default in the `webfold-auth` crate.
2. **kleis-sealed** store: needs `WEBFOLD_KLEIS_DIR` and `WEBFOLD_KLEIS_SEED_FILE` (or `WEBFOLD_KLEIS_SEED`), the same operator
   configuration as `webfold secret-put`. It is the `kleis` feature, compiled only when the binary forwards it (the root
   `webfold` package does through its `secrets` feature, on by default with `platform-auth`).
3. **plain 0600 file**, the labelled last resort: a 0600 file in a 0700 directory, replaced atomically; `status` says so. It is
   always compiled, so a build with neither backend still signs in.

`WEBFOLD_AUTH_STORE=keyring|kleis|file` forces one backend (and fails instead of falling back). The metadata file is
`$WEBFOLD_CONFIG_DIR/auth.json`, else `$XDG_CONFIG_HOME/webfold/auth.json`, else `~/.config/webfold/auth.json`: after the
first sign-in it exists and says which backend holds the tokens, and only the file backend keeps them in it. Tokens have a
redacting `Debug`
and are never printed or logged; `status` and `whoami` show no token. A file written for another issuer is not offered to
this one. Plain `http` is accepted only for a loopback issuer (a local test stack).

## Revocation

Every device token carries `ext.grant`, a digest the login bridge stamps per browser approval; it survives refresh. Revoking a
device (`DELETE /v1/devices/:id` from the console, or a device logging itself out) marks that grant revoked, and the API checks
the grant on EVERY device request: the next request is refused with 403 `device_revoked`, including with an access token
minted a second earlier, and the revoked grant cannot register a replacement. The platform holds no raw token and no Hydra
admin credential, so the refresh token is removed by `webfold auth logout` on the device (or by the owner in Hydra); access
tokens expire in 15 minutes and are refused in the meantime.

## What is and is not sent

Sent only after `webfold auth login` AND an explicit `webfold push` (sync is off by default; dry run shows the exact JSON):

- registration: a device name (your choice via `WEBFOLD_DEVICE_NAME`; the default is the OS name plus 6 hex digits of the hostname hash, never the hostname), a SHA-256 of the hostname, the client version, the OS name;
- usage: counts per day/agent/model, cost in millionths of a dollar as the device computed it;
- sessions: id, agent, model, times, turn and token counts, a SHA-256 of the project path, checkpoint labels.

Never sent: prompts, file or terminal content, paths, the hostname, environment, secrets. Session titles and checkpoint
summaries are content: refused by the server (403) unless the user set `sync_content` on that device, then redacted
server-side by the PII service and FAIL-CLOSED (if redaction cannot run the push is refused and nothing is stored).

## Behaviour of Hydra v26.2.0 the client works around

- It never answers `slow_down`; the client keeps its own interval and still adds 5 s if a server sends `slow_down`.
- After the code's lifetime the token endpoint still says `authorization_pending` (never `expired_token`); the client stops at `expires_in`.
- A denied consent leaves the grant pending until the code expires; the bridge shows its own "Access denied" page.

Local test stack and the live apply: `deploy/auth/DEVICE-FLOW-TEST.md` and `deploy/auth/DEPLOY-RUNBOOK-20261129-device-grant.md` in webfold-webgui.
