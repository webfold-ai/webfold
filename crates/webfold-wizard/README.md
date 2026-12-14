# webfold-wizard

A single Rust command that installs the latest Webfold release and registers the Webfold MCP server with Claude Code, Codex, Cursor and opencode.

This crate lives in the webfold workspace at `crates/webfold-wizard`. It was consolidated from the standalone `webfold-ai/webfold-wizard` repository (Orca item 492) and keeps its crate and binary name.

## Build and test

```sh
cargo build -p webfold-wizard --release
cargo test -p webfold-wizard
./target/release/webfold-wizard all        # install, path, register, doctor
```

## Status

Preview. The crate has `publish = false`. Install, PATH and registration are tested end to end from a local release directory (`--from-dir`; `cargo test -p webfold-wizard` passes 56/56 tests in this workspace). The download path through `gh` has not been run against a published release, because the release it needs has no checksum file yet. Cursor and opencode registration follows their public docs; neither client was started against the result.

## What it does

The wizard downloads the latest stable Webfold release with `gh` and installs it only if the release has a `SHA256SUMS` file and the archive matches. A release without checksums is refused. After the install, `webfold --version` must equal the release tag, or the old binaries are kept as `*.prev`.

It then adds the install directory to `PATH` and edits one entry (`webfold`) in each agent's MCP config file. It keeps every other setting, makes a timestamped backup first, writes nothing on a second run, and refuses a file that is not valid JSON or TOML. `doctor` checks that the install, `PATH` and registrations agree, and exits 1 if they do not. `harness-install` registers the `telos` MCP server and a `PreToolUse` gate hook for Claude Code, and removes the older wiring for them.

## Self-hosted and cloud

The two deployment shapes differ in where the MCP server runs and how a client authenticates:

- **Self-hosted (what this wizard implements).** Webfold runs on the same machine as the agent. `install` puts the release binaries in a local directory, and `register` writes a **stdio** entry whose command is the local `webfold-mcp`. There is no server URL and no token; the process is the server.
- **Cloud / hosted.** The MCP server runs on the platform, not on the agent's machine, so a client needs a **remote endpoint URL and credentials** instead of a local command. This wizard does not write a remote entry and does not manage a token, so it does not cover that path. Nothing here claims an endpoint exists: a hosted user needs the server URL and auth details from the platform, and registers them with the client directly.

`doctor` likewise checks only local installs and local registrations and ignores remote/hosted entries when checking for dead local paths.

Each difference above is covered by tests in this crate:
- `register::tests::self_hosted_registration_writes_local_stdio_without_url_or_token_and_preserves_hosted_entries` (verifies all four agents receive local stdio/command entries with no `url`/`headers`/token while existing remote/hosted entries survive untouched, including under `--prune-dead`).
- `doctor::tests::doctor_checks_local_registrations_and_does_not_flag_hosted_remote_entries_as_dead` (verifies `doctor` validates local `webfold-mcp` registrations and never flags hosted remote entries as dead).

## Quick start

```sh
cargo build -p webfold-wizard --release
./target/release/webfold-wizard all        # install, path, register, doctor
```

Commands: `install`, `path`, `register`, `doctor`, `all`, `harness-install`.

Options: `--home`, `--bin-dir` (default `~/.local/bin`), `--agent claude|codex|cursor|opencode|all`, `--version TAG`, `--libc gnu|musl`, `--repo OWNER/NAME`, `--prune-dead`, `--dry-run`, `--offline` (`doctor` only). Use `--dry-run` first. Tests: `cargo test -p webfold-wizard`.

## Scope and non-goals

- In scope: installing Webfold, fixing `PATH`, registering the local MCP server.
- Not covered: Antigravity and Pi (Pi has no MCP config block). opencode comments and trailing commas (JSONC) are refused, not rewritten. Only the newer opencode `mcp.servers` key is written.
- Not covered: remote MCP endpoints, hosted authentication tokens, or any cloud registration (see above).
- `--prune-dead` removes only entries whose absolute command path no longer exists.
- `install` rewrites the binaries on every run, even at the same version.

## Licence

Apache-2.0, inherited from the workspace. See [LICENSE](../../LICENSE).

## Attribution

No `ATTRIBUTION.md`. JSON handling comes from `wirefold` (built on `apeiron`) and SHA-256 from `apeiron`; both are pinned in `Cargo.toml` to the same revisions the workspace root uses (a second revision would be a second crate in the graph).

## Security contact

Report vulnerabilities privately as described in [SECURITY.md](../../SECURITY.md). Do not open a public issue.
