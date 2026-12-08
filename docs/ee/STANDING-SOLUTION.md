# The standing solution: where the core ends, and how that stays true

2026-10-05. This supersedes the one-move-at-a-time framing. The extraction is done
(`webfold-ai/webfold` PR #26, `webfold-ai/webfold-ee` main `1b92ccd`); this document is about what holds
afterwards, because the failure mode of a split like this is not a bad first cut — it is slow erosion
back into the core, one convenient `use` at a time.

## 1. Where things are (answering "where did you push EE")

| What | Where | Ref |
|---|---|---|
| Enterprise Edition crate | `github.com/webfold-ai/webfold-ee`, branch `main` | `1b92ccd` |
| Core, with the extraction | `github.com/webfold-ai/webfold`, branch `yokoszn/ee-extract` | `702a43b`, PR #26 |
| Boundary spec + doctrine | `webfold-ee/docs/EE-SCOPE.md` | in `main` |
| Citation-graph spec (the other half of this) | `webfold` branch `yokoszn/citation-graph`, `docs/CITATION-GRAPH-SPEC.md` | `e69c468` |
| `.seed` format + regulated-domain doctrine | `memoryfold/docs/SEED-CITATION-SPEC.md` | in flight, agent `ctx_d43d00c6f829` |

Local: `~/projects/webfold-ee` (main checkout), `~/orca/workspaces/webfold/ee-extract` (core branch).

## 2. The rule for what moves — one sentence, decidable

**A capability moves out of the core when it collects third-party data, needs a privilege the user
did not ask for, or is per-customer state. Everything else stays.**

That rule, applied honestly, is why `scan`, `scan-raw`, `syscall`, `sandbox` and `headless`/`cdp`
stayed. A network planner touches nobody's data; a Landlock sandbox makes untrusted content safe;
headless acquisition is needed by rendering, crawling and acquisition alike. Gating those would not
protect anyone, it would only make the open build worse — and an open build nobody uses is not a
licence strategy, it is a press release.

Two corrections to earlier drafts, recorded so nobody re-derives them:

- The split is **not** a licence boundary. Both crates are Apache-2.0 (superseding the earlier GPL
  decision). Anyone may read both. Any argument that the split prevents a competitor from inheriting
  the capability is false and must not appear in sales material.
- The SaaS platform is a **separate closed image** that consumes the core over its API. It is not a
  closed fork of the core, and it never links it.

## 3. The three gates, and why there are three

| Gate | Where | What it stops |
|---|---|---|
| **Build-time (cargo features)** | `webfold-ee/Cargo.toml`: `default = ["ee"]`, everything else off | an OSS build compiling a privileged or third-party-collecting path at all |
| **Entitlement (the image)** | the SaaS image's manifest: which features, which policy, which limits | a paying/unpaying distinction that survives a rebuild |
| **Scope (code)** | `policy::admit()` on every probe and every MCP call | the wrong *kind* of collection, on any build, for any customer |

The first two are commercial. The third is the one that is not negotiable and the one the earlier
plan was missing: a feature flag decides what is *compiled*, never what is *allowed*. That is why
`policy.rs` exists in the same crate as the probes — a doctrine in another repo cannot gate a tool in
this one, which is exactly why webfold's MCP surface could not enforce it and webfold-ee's can.

## 4. How the boundary stays true — mechanics, not intentions

Erosion is a diff, so the defence is a diff check. Three tests, in the gate, that go red when the
boundary is broken:

1. **In `webfold` — `tests/ee_boundary.rs`.** Asserts the moved surface has not returned: no
   `src/osint*`, no `src/fetch_tor.rs`, no `tor` feature and no `arti-client`/`tor-rtcompat`/`http`
   dep in `Cargo.toml`, no `osint_` MCP tool name. Anyone who re-adds them to "just fix a build"
   fails CI instead of quietly undoing the split.
2. **In `webfold-ee` — the scope tests** (`policy.rs`, 10 tests, mutation-verified). Remove a refusal
   branch and a named test goes red.
3. **In `webfold-ee` — `mcp_osint.rs::the_tool_path_uses_a_scope_that_is_admissible`.** Every entry
   point's declared scope must be inside the doctrine; widen a scope and this fails first.

None of these are shell scripts watching a path. They are tests, so they run in the same gate as
correctness and cannot be skipped by someone who only wants the build green.

## 5. The standing architecture, one layer up

The extraction is one seam in a structure that the other three asks (citation graph, `.seed`,
accuracy doctrine) all land in. Drawed once:

```
  ingest (webfold core)            the ONE lift; every surface becomes a Term
        |
  capture (warc)                   path + record id + byte offset + length + hex digest
        |
  statement (citation graph)       an atomic, content-addressed claim; MAY cite another statement
        |                           supported_by | contradicts | derived_from; cycles refused at write
        +-- scope (policy.rs)      a statement about a person is refused at write; joins > 8 refused
        |
  store (.seed)                    boot image of the graph; self-verifying summary digests
        |
  read (memoryfold)                pyramid views + PageIndex retrieval; the model ranks
        |
  prove (telos)                    Cedar: is this evidence complete?  ZEN: is this rate sane?
                                   Numscript declined — its domain is metered value, not claims
```

The invariant that makes it coherent: **the model ranks, the substrate proves.** No accuracy claim
about a model relaxes any row in the regulated table (21 CFR 11, FRE 902, AI Act Art. 12, DO-178C).
A claim that cannot be walked to a byte range in an archive is not a citation.

## 6. What this commits us to

- The core's **API is the product surface** the SaaS image depends on, so it stays narrow and
  versioned. Additions yes; silent behaviour changes no.
- Every probe emits a **statement with an `ArchiveRef`** or emits nothing. Fail-closed is not a
  preference; it is the reason the output is admissible at all.
- `policy.rs` changes only by a commit that adds the refusal *and* its test, or by an explicit
  scope decision recorded in Operately. Widening scope is a product decision, never a refactor.
- The core stays buildable and useful with zero EE features. If someone can make the OSS build worse
  by turning a flag off, that is a bug in the split, not a pricing decision.

## 7. Open, in order

1. Merge PR #26 (it is the only thing keeping the boundary honest).
2. `webfold-ee`: wire `policy::admit()` into every existing probe body, not just the MCP surface —
   the CLI path needs it too (Operately `webfold-ee-enforce-the-in-…`).
3. `webfold-ee`: build the SaaS image + entitlement manifest (`webfold-ee-the-saas-image-…`).
4. Citation graph: `Statement`, then the recursive edges, then `.seed`
   (Operately `citation-graph-*`, five tasks).
5. `.seed` format lands once, imported from the memoryfold spec — do not fork it.