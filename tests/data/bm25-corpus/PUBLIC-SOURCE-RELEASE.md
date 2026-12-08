# Public-source boundary checkpoint — item101

Operately: `edition-split-provider-3CXBtJ5JsiP8iAL8Abc4I` · LF1 · LFM1c.
**Draft source checkpoint, not permission to publish or merge.** Item59/Home owns
visibility, history/licence clearance and publication; item72 owns iotaDB changes.

Status 2026-12-08 (Orca item 59): this checkpoint is the record at its date. Its source changes merged in PR #265;
the repository was published afterwards, so the "private" and "blocked by visibility" statements below describe
the checkpoint, not the current state. The qualification commands in "Exact future acceptance route" were run on the
build box at publication; their results are in the publication PR.

## Identities and evidence boundary

- Freshly queried Webfold default `main`: **c7031ddba5727eab315bc4c7503f0429f9b0f162**,
  private, no open PR at initial inspection; local HEAD matched and staged/unstaged
  state was clean. Source candidate checkpoint: **3f9db260446295a989e407f580e16d561a8f8727** (the accompanying
  release-packet commit supplies the final draft PR HEAD).
- Read-only iotaDB default `main`: **e43484fc8d61b5b208fc1081e2b70c3e4d39ab57**, private.
  Its separately owned [draft114](https://github.com/webfold-ai/iotadb/pull/114) remains
  open/draft at **247a6968d0c40c08665f4ef31ee20d564f5e029d**. No iotaDB file was changed.
- Registered iotaDB checkout is older (`d3b82148`) and has unrelated untracked
  worktrees; only status/identity were read there. All current iotaDB source below
  came from GitHub contents/tree endpoints pinned to `e43484fc`, never fetch/reset/build.
- Consumer observations: `webfold-saas-api` **d89e8168a76ccf4c0a8366b0cdf011380ba80a98**;
  `webfold-webgui` **fc8d73a4b5b5e7ff160119140806a4256886dbdc** (identity only; no GUI
  implementation audit). No API/GUI/payments/marketing/deployment repository was edited.
- Session metadata: `openai-codex/gpt-6.1-sol`. No provider/auth configuration changed.
- **anchor** = inspected source, not runtime correctness. All new Rust tests, Nix
  evaluation/builds, live smoke, aggregate gates and product negative mutations are
  **UNRUN** under the source-only lease. Compiler-free results are listed separately.

## Webfold capability and ownership inventory (anchor)

| Capability | Owning source / actual path | Default/optional and local configuration | SaaS consumer / remaining action |
|---|---|---|---|
| HTML extraction, DOM, conversion | Webfold `src/html_extract.rs`, `dom.rs`, `document.rs`; superdocuments/transcode/ruler | Core library; native adds fetch/document plumbing. No account or model key for local HTML. | Hosted API calls engine; no reverse API dependency found in root/workspace manifests. Preserve APIs. |
| CLI, MCP, standalone HTTP | Webfold `src/main.rs`, `src/bin/webfold_mcp.rs`, `src/bin/webfold_api.rs` | All require `native`; supported reduced HTTP configuration is `native,secrets,osint`, not a newly certified native-only build. HTTP needs local API bearer, fixed scope and two iotaDB addresses. | Hosted HTTP wrapper is a separate product surface, not a mandatory self-host dependency. Nix now declares `webfold-api` too. |
| Search, crawl, indexing and fusion | Webfold `src/search/service/{mod,host,http,index,meta}.rs`, `src/iotadb.rs`; BM25 in iotaDB `bm25` | Default native paths; `WEBFOLD_SEARCH_ENGINES`, family weights, local store endpoints and optional `IOTADB_KEY_FILE`. Scope is trusted startup/caller input, not an untrusted body field. | SaaS manifest explicitly consumes Webfold with `default-features=false`, `native,secrets,osint`, pinned to `299a9fc2`, not this candidate. Items97–100 own pin/consumer acceptance. |
| Local keys, ACLs, browser sessions, secrets/TOTP | Webfold local clients, CDP/profile modules; iotaDB Kleis | Preserve `secrets` default, local sealed-store support and store AUTH/Bearer. Platform login is not local store authentication. | No deletion or replacement; clients and public library interfaces unchanged. Runtime retest still required. |
| Operator LLM / BYO providers | Webfold `src/llm.rs`, `src/cli/ask.rs`, search engine modules | `ask` is extractive without `--llm`; LLM mode accepts operator `OPENAI_API_KEY` and optional `OPENAI_BASE_URL`, refuses missing key. Native search does not need a Webfold platform key. | Hosted tenant-key storage/approvals remain in SaaS API; no platform key is added to core. Do not claim every commercial provider has a key-management UI in core. |
| Platform device login and session/usage push | In-tree reusable client `src/crates/webfold-auth`; CLI adapter `src/cli/auth.rs` | **Changed:** `platform-auth` is default-off; enables existing auth/sync/push. `secrets` weak-forwards `webfold-auth?/kleis` only when opted in. Issuer/API defaults stay in optional client; no fallback login in engine paths. | Existing direct auth-crate consumers retain API/defaults. Build CLI with `--features platform-auth` to retain platform commands; off-build returns `platform_auth_disabled`, exit2. |
| Events, audit chain, destination policy | Webfold `src/net_policy.rs`, `src/watch.rs`; the audit chain crate `computer-audit` moved to `webfold-saas-api` (`crates/computer/`, Orca item 267, 2026-12-07) | Destination policy and watch retained; the tenant-scoped audit, signer and receiver are no longer in this tree, so there is no root events re-export to make. | Old boundary document's re-export/watch-delivery/inbox steps are historical proposals, not shipped-capability evidence. Service registry/retries/tenant inbox belong to API owner. |
| Browser/CDP, OSINT, rendering, sandbox | Webfold native modules (the Landlock `sandbox` feature stays); the desktop/mobile computer-use crates (`computer-*`, `atspi-*`) moved to `webfold-saas-api` in item 267 | Existing default `osint`, `view`, `bundled-fonts`; optional sandbox/scan require operator runtime/permissions. Chromium acquisition requires operator CDP endpoint. No SaaS provisioning is added. | Preserve reusable capabilities; hosted sandbox allocation is a separate control-plane obligation. No parity, FIPS or performance claim. |
| Hosted accounts, billing, entitlements, provisioning, console | `webfold-saas-api`, `webfold-webgui`, payments (other owners) | Not required by the root engine. SaaS API's inspected manifest includes payments/entitlement packages; no attempt to make it a no-billing self-host build here. | Items97–100; independent Ory/tenant/provider/hosted acceptance. No speculative moves or renames. |
| Reproducible build machinery | Webfold `flake.nix`, `flake.lock`; public caretaker `nix/` | **Changed:** private hosting-runtime replaced by public caretaker at `b8cda7e4`; all Cargo Git sources derived from lock, not stale manual list. Exact helper lock copied from pinned iotaDB. | No private control-plane build-helper source remains in candidate flake lock. Evaluation, sandbox build and anonymous fetch/build still unrun. |

### Features and source resolution

Root defaults remain `native,bundled-fonts,osint,view,secrets`. Declared non-default
features: `platform-auth`, `scan`, `scan-raw` (scan + libc), `sandbox` (Landlock),
`residential-proxy` (retained compatibility no-op); implicit optional feature `zip`.
`osint` and `view` imply native. `secrets` implies native + Kleis but **not** platform auth.
Platform auth implies native + the optional in-tree client. Workspace builds still
include that client's own default keyring feature; `keyring`/`kleis` are its separate
storage features. None of this removes an optional Git source from Cargo resolution.

Default/root unconditional Git dependencies: transcode, ruler, superdocuments,
apeiron, wirefold, and iotaDB BM25. Native adds transport/calamine; secrets adds
Kleis from the **same iotaDB source**, not an unnecessary database runtime dependency
for CLI extraction. QA pulls glossa (desktop AT-SPI, which pulled conduit, moved to `webfold-saas-api` in item 267). These are real
callers, not candidates for deletion merely because they enlarge source resolution.
The lock is a workspace/all-target superset, **not** a resolved per-feature proof.

Webfold lock: **10 Git SourceIDs / 8 repositories** (11 / 9 before item 267 removed telos with atspi-mcp), with two apeiron and two wirefold
revisions. Anonymous exact-commit API probes returned200 for ten SourceIDs (telos among them, before item 267) and404
for iotaDB `62cf42e935b44d9a50cab01828a59d44cdb47eee`. Authenticated repository metadata
says iotaDB is private: this is an access blocker, not evidence that the source is missing.
The former hosting-runtime pin also returned404; the replacement public caretaker
pin returned200. Commit API availability is **not** anonymous Git clone/build proof.
Exact source identities and compiler-free receipts: [release-boundary-evidence.json](release-boundary-evidence.json).

## iotaDB read-only boundary audit (anchor)

Pinned source links use
[`e43484fc`](https://github.com/webfold-ai/iotadb/tree/e43484fc8d61b5b208fc1081e2b70c3e4d39ab57).

| Capability | Actual owner/path and feature path | Self-host configuration / SaaS relationship | Concrete action and owner |
|---|---|---|---|
| Storage, HTTP/RESP/PG faces, posting and journals | iotaDB root `src/lib.rs`, `iotadb-server/{Cargo.toml,src/main.rs}`, `iotadb-log`; server default features empty, engine default native | Standalone local process; explicit data directory; no platform Ory/account lookup found in inspected startup path. Webfold consumes HTTP/RESP, not a hosted provisioner. | Keep reusable storage; item72 validates current server/consumer gates. This audit does not certify every module or durability face. |
| Authentication/ACLs/tenant coordinates/audit | `iotadb-server/src/face_auth.rs`; `auth/kleis/src/{lib,tenant}.rs`; local `iotadb-mint-key` | Local Kleis dir and tenant, key scope `iotadb:access`; default loopback, missing config refuses. Same local key authenticates HTTP Bearer, RESP AUTH and PG password. Local tenant IDs and audit records are not SaaS-only. | **No removal.** Webfold quickstart/smoke corrected for these requirements; item72 owns actual server validation. |
| Reusable identity/token facilities | `auth/kleis/Cargo.toml`, optional `oidc`, `delegation`, `columnar` | Defaults empty; SHA2 is unconditional; optional JWT/ES256, delegation via aim, typed wire features. These implement generic local identity, not mandatory platform login. | Keep feature behavior. Source resolution still sees optional Git repositories. No assignment to alter iotaDB. |
| Memory/citations/model facilities | root manifest and `src/memory/{judge_llm,citation,screen}.rs` | Engine root directly depends on model/guard/security libraries. Declared `citations` and `vlm` opt into reqwest; model endpoint configuration is operator-owned. Not evidence that these dependencies are unnecessary. | iotaDB owner must separately reconcile `llm-judge` cfg/documentation against declared root features before claiming it is shipped. No silent feature removal here. |
| Replication/catalog/simulation workspace | `cluster/Cargo.toml`, `crates/iotadb-catalog/Cargo.toml`, `sim/Cargo.toml` | Cluster depends on local log, Tokio/TLS; not platform cell launcher. Catalog default excludes `pinned-contract`; that optional contract requires `tracing_unstable` and Lakekeeper IO. Simulation uses caretaker-harness, a reusable test dependency. | Retain native mechanisms. Hosted cell/VM/residency policy remains outside core; item72/PR114 owners decide any implementation follow-up. No clustering promise. |
| Build/dependency closure | `Cargo.lock`, `flake.nix`/lock | Public caretaker helper; **17 locked Git SourceIDs**, all returned200 from anonymous exact-commit API probes, including legacy Webfold redirects and Lakekeeper forks. Root repository is still private. | Item59 controls visibility after compliance; item72 validates default/all-feature/catalog/FIPS paths. No anonymous clone or build was attempted. |

Read scope: root/server/Kleis/BM25/cluster/catalog/codeindex/sim manifests; root lock;
root library, server main/auth/key minting; Kleis lib/OIDC/tenant; selected memory
callers; Nix files and auth runbook. This is not a whole-source URL/secret/history
scan. No mandatory SaaS runtime edge was found **in that scope**. The current private
root and release/compliance gates remain blockers; do not infer public readiness
from all dependency commit endpoints being reachable. Draft114's S3 work is not
evidence of complete durability and was not incorporated or changed.

## What changed and compatibility

- `Cargo.toml`, `src/main.rs`, `tests/platform_auth_boundary.rs`: optional platform
  client and compile-time command boundary. Three new Rust tests cover real local
  extraction with fresh HOME, command refusal/opt-in status, and actual default,
  reduced-local-secrets and opt-in resolved root graphs. **Zero Rust tests executed.**
- `tests/saas_boundary.rs`: resolves all-feature/all-target package graph (including
  optional/aliased billing package families), rather than rejecting a legitimate
  local `webfold-api` binary name anywhere in manifest text. Existing other assertions retained.
- `flake.nix`, `flake.lock`, `docs/NIX.md`: public reusable build helper; lock-derived
  complete Git input map; standalone HTTP binary added without removing old packages,
  changing test exclusions or weakening policy. Lock provenance is exact pinned iotaDB.
- `tools/webfold/{check.sh,controls.sh,review_corpus_gate.sh,verify_perf_units.py,check_dataset.py}`:
  moved frozen **input** paths repaired; descriptor-embedded `benchmarks/review/...`
  **destination** paths are deliberately unchanged. No gate was skipped.
- `tools/webfold/selfhost_smoke.py`: real local store key minting before server lock,
  authenticated clients, fresh HOME and unauthenticated RESP denial on each start.
  Never run in this source-only session. CLI remains backward-compatible; optional
  `--iotadb-mint-bin` defaults to sibling binary.
- `README.md`, `docs/{SELF-HOSTING,SAAS-BOUNDARY}.md`: current configuration separated
  from historical design/measurements. Public library/caller signatures and local
  key/secret/search interfaces unchanged. Hosted consumer needs its own pin update and tests.

## Checks actually executed

| Command / observation | Exit/result | What it proves, and does not |
|---|---|---|
| `git diff --check` per source slice | 0 | Whitespace only, not rustfmt or compilation. |
| Python TOML assertions on optional auth/defaults/weak forwarding | 3 passed | Source feature declarations, not resolved Cargo graph. |
| `bash -n tools/webfold/check.sh tools/webfold/controls.sh tools/webfold/review_corpus_gate.sh` | 0 | Shell syntax, not full gate execution. |
| Python AST parse of self-host smoke | 0 | Syntax only; no process/service/credential operation. |
| `TMPDIR=<own-worktree-cache> python3 tools/webfold/verify_perf_units.py --controls --receipt <own-cache>/perf-controls.json` | 0 | Six disposable synthetic reporting/monitor mutants each exit1, clean restored; no product performance measurement. Source hashes in evidence JSON. |
| `python3 tools/webfold/check_dataset.py` | 0, planned manifest has0 pages/domains | Receipt schema/path only, explicitly **not** dataset completion. |
| `TMPDIR=<own-worktree-cache> python3 tools/webfold/check_dataset.py --controls` | First run1 (old suffix path absent); after fix0 | Eleven receipt mutants rejected; complete synthetic release passes, incomplete synthetic release fails, clean restored. No gold-semantic claim. |
| `python3 tools/webfold/check_repair_ledger.py` | **1** | Existing `CORE-01 src/html_extract.rs` needs re-review; that source was not modified here. Not hidden or bypassed. |
| Flake lock byte comparison to pinned iotaDB + JSON root graph assertions | 0 | Inherited exact lock, no fabricated NAR hash; not Nix evaluation/build. |
| Local Markdown targets / evidence JSON syntax | 31 targets,0 missing; valid JSON | Local document paths only; no hosted URL or beta-link check. |
| `wc -l src/main.rs` and baseline source count | 2639 vs2625; exemption ceiling1600 | Existing structural overrun, increased14 lines by explicit feature gating; no new exemption added. |
| Anonymous commit API probes | Webfold10/11 reachable; iotaDB17/17; new caretaker200 | Source accessibility observation only; private-source404 is blocked access, not a compile failure. |

No Cargo, rustc, C compiler, Nix build/eval, installation, SSH, container build,
production call, deployment, merge, visibility or history rewrite was run.

## Exact future acceptance route — unrun, coordinator-executed after admission

Use the existing serial caretaker/Crane Nix builder, not an owner-run workaround.
The repository has no devenv recipe to certify: use its actual pinned `nix develop`
shell (or the coordinator's existing equivalent admitted devenv wrapper), without
installing tools or modifying shared helper/configuration. [NIX.md](NIX.md) defines inputs.

From an isolated clean checkout at the **final PR candidate SHA**, with separate
admitted build output/evidence directories:

```sh
nix build --no-update-lock-file .#webfold .#webfold-mcp .#webfold-api .#flaresolverr .#webfold-scanner
nix develop --no-update-lock-file --command cargo test --locked -p webfold --test platform_auth_boundary --test saas_boundary
nix develop --no-update-lock-file --command cargo test --locked -p webfold --features platform-auth --test platform_auth_boundary
nix develop --no-update-lock-file --command cargo build --locked --release --no-default-features --features native,secrets,osint --bin webfold-api
nix develop --no-update-lock-file --command cargo check --locked --no-default-features
nix develop --no-update-lock-file --command cargo check --workspace --all-targets --all-features --locked
nix flake check --no-update-lock-file
nix build --no-update-lock-file .#webfold-sbom
nix run --no-update-lock-file .#repro-check -- .#webfold
```

After resource admission, the coordinator creates a **separate** checkout of iotaDB
at `e43484fc8d61b5b208fc1081e2b70c3e4d39ab57`, never builds in the shared registered checkout:

```sh
# In that admitted iotaDB checkout:
nix develop --no-update-lock-file --command cargo build --locked --release -p iotadb-server
# Back in the admitted Webfold checkout (IOTADB_BUILD is that absolute checkout path):
python3 tools/webfold/selfhost_smoke.py \
  --api-bin target/release/webfold-api \
  --iotadb-bin "$IOTADB_BUILD/target/release/iotadb-server" \
  --iotadb-mint-bin "$IOTADB_BUILD/target/release/iotadb-mint-key" \
  --work-dir "$PWD/target/item101-selfhost-smoke"
IOTADB_SERVER_BIN="$IOTADB_BUILD/target/release/iotadb-server" \
  nix develop --no-update-lock-file --command cargo test --locked --lib search::service -- --include-ignored
nix develop --no-update-lock-file --command bash tools/webfold/check.sh
nix develop --no-update-lock-file --command bash tools/webfold/controls.sh
```

The smoke work directory must be new; it retains its disposable local keys/data/logs
privately. It checks API401/unknown-field400, actual crawl/index, private-target denial,
live native search, restart cache/corpus continuity and store NOAUTH. Required ignored
search tests include existing scope and RAM-only controls. This session did not run them.

Meaningful product mutations, in the admitted **disposable** build tree only:

1. Add `platform-auth` to root default features → default resolved-graph assertion
   must fail even when tests themselves were compiled with platform auth enabled.
2. Replace weak `webfold-auth?/kleis` with strong `webfold-auth/kleis` → reduced-local
   graph must fail, proving local secrets cannot silently re-enable platform linkage.
3. Bypass the off-build `auth/sync/push` refusal → real CLI command test must fail
   (not merely a source substring assertion); opt-in status and local extraction remain positive controls.
4. Inject an optional/renamed forbidden control-plane package → first establish valid
   resolution, then all-feature graph gate must reject its **real** package name.
   Lock mismatch/download failure alone is not the intended negative-control receipt.
5. Open the store or remove Webfold client-key use → real smoke's NOAUTH/readiness
   checks fail; remove index scope separation → existing live scope test fails.
6. Restore private hosting-runtime helper or omit a locked source input → fresh,
   no-credential Nix dependency/build gate must fail. Cached authenticated evaluation
   is not a substitute. Restore all mutants and require clean GREEN before acceptance.

Anonymous acceptance waits for item59: clean HOME, no Git credential helpers/tokens,
no SSH agent, no authenticated source cache, then clone the exact candidate and repeat
locked closure/build/smoke. Credentials must never be printed or copied into receipts.
This is **blocked by current visibility**, not a product test failure.

## Release blockers, owners, next action

| Blocker | Owner / bounded clearing action |
|---|---|
| Webfold/iotaDB private; locked BM25/Kleis pin inaccessible anonymously | Item59 publishes only after licence/history/build gates; verify exact reachable pin and then anonymous clone/build. Do not delete real BM25/Kleis callers. |
| Candidate Rust/Nix/runtime and negative controls unrun | Coordinator admits targeted serial Nix/Crane builds above, records exact SHA/exits/test counts, returns failures to this PR owner. Draft is not ready to merge. |
| `.github/workflows/ci.yml:56` still uses missing `benchmarks/review-bundle` input | Attempted tool edit was rejected by governance path guard matching `.git` inside `.github`; no workaround used. Coordinator/guard owner must permit the one-line change to `bench/webfold/benchmarks/review-bundle`, retain materialization and checks. |
| Frozen ledger fails `CORE-01` on untouched `src/html_extract.rs` | Existing parser/evidence owner re-reviews that source and updates provenance through the ledger's supported mechanism; no bypass or fabricated historical result. Other aggregate failures may remain unobserved. |
| CLI already exceeds acknowledged structural ceiling | `src/main.rs` was2625 lines on baseline against ceiling1600, now2639. CLI/perimeter owner must extract bounded modules under a separate owned slice; do not raise the exemption or pretend aggregate structure passed. |
| Licence/provenance and no-copyleft acceptance incomplete | Item59/LFM1c/compliance: root manifests Apache-2.0; pinned transcode `8e65c5af` declares **MIT** and carries LICENSE-MIT (old deny comment is stale); both locked apeiron manifests declare Apache-2.0 and include LICENSE/NOTICE. These are source facts, not full grant/provenance clearance. |
| Current policy/notices need reconciliation | `deny.toml` still allows MPL-2.0 despite owner's no-copyleft direction; no policy change here. The desktop workspace crates, their `LICENSE-MIT` and the MIT/TWN Systems and drumsd/tapflow notices moved to `webfold-saas-api` with item 267; packaging copyright is placeholder. Compliance must record TWN Group Pty Ltd for first-party material while retaining true upstream grants/notices, not blanket-substitute/relicense. Font OFL and all resolved source/binary assets need explicit disposition. |
| Tree/history/private-information scan unrun | Item59 performs redacted exact-candidate tree + reachable-history scan with named coverage; this audit read source paths/manifests/locks only, never secret files. Absence of findings here is not a secret-free/history certificate. |
| Hosted API still pins older Webfold; beta gates independent | Items97–100 own consumer pin/compatibility, Ory/tenant/provider isolation, deployment/restore and actual beta destination. Coordinate iotaDB changes with item72/draft114 before assigning writes. |

Publication order: compliance on exact dependency pins → iotaDB visibility/reachable-pin
acceptance → anonymous Webfold dependency/build acceptance → Webfold visibility/readback
under item59 → LF5 public-source CTAs. Hosted-beta CTAs require their separate acceptance.

## LF5 marketing handoff (no marketing repo edits)

Read-only context: `webfold-marketing` main
**427e40ee58b9cdec3aeb33c74eeab724cd93edf8**, `README.md`, `brand/README.md`,
`blog/README.md`, `docs/CLAIMS-REGISTER-DISCIPLINE-2026-11-24.md`. No literal DRAFTS
path was discovered in that pinned tree; existing blog posts are drafts/as-written,
not current product evidence. Retain **Webfold** brand and the existing evidence rule.

| Claim/capability | Self-host | Hosted | Evidence/status and safe CTA |
|---|---|---|---|
| Local HTML/document conversion, CLI and MCP | Operator machine; no Webfold SaaS account | May be exposed by hosted wrappers | [README](../README.md), [examples](cli-examples.md), real source paths above: **anchor**, candidate smoke unrun. “Explore the source and examples” only after anonymous repo access. |
| Search/crawl HTTP and native search | Local bearer, fixed scope, operator iotaDB; no mandatory platform provider key | Managed wrapper can add tenant-key policy | [SELF-HOSTING](SELF-HOSTING.md), `src/bin/webfold_api.rs`, service code: **anchor**, current runtime acceptance pending. “Run Webfold yourself” requires published source closure + accepted quickstart. |
| Browser acquisition | Operator-provided Chromium/CDP | Hosted runtime subject to beta acceptance | [BROWSER](BROWSER.md): **anchor**, no browser-parity/latency promise. |
| LLM/provider credentials | Operator BYO; extractive answer available without LLM | Tenant BYO/platform policy belongs to hosted API | `src/llm.rs`, hosted manifest: **anchor**, no free platform key implied. |
| Platform device login/sync | Explicit optional build + user opt-in, not an install prerequisite | Platform service/account required for those operations | `platform-auth`, auth client: **anchor**, opt-in command tests unrun. |
| Hosted account, console, entitlements and managed operation | Not a core dependency | SaaS-only ownership, separate acceptance | “Request hosted beta access”; destination **must be supplied/verified by beta owner**, not an invented signup route or a claim that beta is live. |

Source CTA target: `https://github.com/webfold-ai/webfold`; docs/examples targets are
its `docs/SELF-HOSTING.md` and `docs/cli-examples.md` at the accepted candidate. All are
currently private prerequisites, not working anonymous CTAs. The install-script URL
in old INSTALL notes is not a confirmed live route; do not publish a curl installer.
No hosted production endpoint was contacted in this lane; beta/signup CTAs remain
uncertified. LF5 should check actual canonical/social metadata and links in its own lane.

Conditional announcement copy, **not for posting until gates clear**:
“Webfold brings web extraction, document conversion, crawling and search to your own
machine through a Rust library, CLI, MCP server and standalone API. Self-host without
a Webfold SaaS account; configure your own storage and any optional providers. Explore
the source and examples, or request access to the separately operated hosted beta.”

Do not add pricing, customer proof, corpus size, benchmark superiority, complete
durability, clustering or FIPS validation. This checkpoint measured none of those.
