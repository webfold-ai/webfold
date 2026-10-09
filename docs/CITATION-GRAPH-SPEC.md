# Citation graphs: citations that cite citations (webfold)

Status: spec, 2026-10-05. Operately parent `sentence-level-citation-EzacMetGQ3Prh0sYNqzwMG`
(Ptyktos) + the webfold tasks cut from §6. Companion spec in flight:
`memoryfold/docs/SEED-CITATION-SPEC.md` (agent `ctx_d43d00c6f829`).

## 0. Why this is a webfold change and not a new subsystem

webfold already has both halves of the problem and no join between them:

| On disk today | Where |
|---|---|
| WARC writing with CDX index + SURT stable coordinate, record byte offsets | `src/warc/mod.rs` (`WarcWriter::cdx_path`, `surt_for`, `WarcSummary`) |
| The OSINT face returns findings with **no pointer back to the response that produced them** | `src/osint/{ip,phone,username,sites,calibrate}.rs` |
| The universal lift — every surface becomes `Term` | `src/lift.rs` |

So `webfold osint username foo` currently emits "found/not found on N sites" and the evidence
lives in a socket. That is the same failure mode as an unsourced claim in a report, and it is the
one thing a regulated domain cannot accept (21 CFR 11 audit trail; FRE 902(14) process
authentication; EU AI Act Art. 12 logging). **The fix is to make every probe emit a citable
statement, not to add a citation system** — webfold's lift is what makes it one surface, not a parser
(the LF-17 law).

## 1. Concepts lifted from `opensanctions/followthemoney`

Read 2026-10-05 from the GitHub API (repo: "Data model and processing tools for investigative
entity graphs", MIT, Python). The value is not the code, it is the **decomposition**: they made the
atomic claim a first-class, content-addressed object decades ago and OSINT has to live inside it.

| FtM concept | Source | What it gives us |
|---|---|---|
| `Statement` | `followthemoney/statement/statement.py:37` — "A single statement about a property relevant to an entity" | Our `Citation` becomes a *statement*: one property of one subject, one value, one provenance. A quote is not a string with a link, it is an atomic, addressable claim. |
| `Statement.id = generate_key()` | same file: `id` defaults to a generated content key | **Content addressing gives dedup and tamper-evidence for free**, and matches the digest law already in `memoryfold/src/citation.rs` (hex digest of `quote`). Two agents citing the same sentence produce the same id. |
| `canonical_id` vs `entity_id` | `__init__` / `entity_id` property | The claim is *observed on* one entity but *canonical to* another. **This is citation-to-citation**: dataset B states something about the thing dataset A named, and the link survives renaming. |
| `dataset`, `origin`, `first_seen`, `last_seen`, `lang`, `external` | `Statement.__init__` | Provenance **and freshness**, separately: what we observed, when we first saw it, when we last did, and whether it came from outside. 21 CFR 11's "when/who/what" audit trail in five fields. `first_seen != written_at` is the field that catches a stale answer presented as current. |
| `value` vs `original_value` | same | Normalised value **and** the literal string it came from; `original_value` is dropped when equal. This is exactly the verbatim-vs-normalised split our byte-range invariant enforces. Keep the literal; never let normalisation eat the quote. |
| `prop_type` from a schema | `get_prop_type(schema, prop)` | A `date` property cannot hold a name. Typed properties stop "source" holding an author. |
| `Proxy` = the merged statements of an entity, with referents | `followthemoney/proxy.py` | The merged view ≠ the statements. Never collapse them: the merged view is what a reader sees, the statements are what a regulator audits. |
| namespace / dataset as a first-class source | `followthemoney/namespace.py` | Sources are named, versioned things ("US OFAC SDN 2026-10-01"), not free strings. |

**What we deliberately do not lift:** their identity-resolution model. Merging `x` and `y` because
their names are similar is a probabilistic decision; in a regulated citation graph a merge must be an
explicit, recorded assertion with its own evidence, or it does not happen. Similarity proposes, a
statement disposes.

## 2. The recursive model

A citation may cite a citation. Three cases, all legal, all currently impossible:

1. **Support** — "the 2019 filing supports this claim": `value = <citation id>` on a `supported_by` property. Chain: filing → statement → claim.
2. **Contradiction** — `value = <citation id>` on `contradicts`. The graph must be able to carry a
   refutation, not only support; an evidence graph that cannot express disagreement will be
   read as advocacy.
3. **Derivation** — a summary that was *built from* specific citations: `derived_from = [ids]`. This
   is the pyramid summary's provenance: every level of the pyramid is a statement about the level
   below, so a reader can walk from an abstract to the byte range in the WARC.

Rules, each a hard error and never a warning:

- **Cycles are rejected at write.** `A cites B cites A` is not a deep chain, it is a loop; it makes
  the "verify with the source deleted" property undecidable. `CycleDetected` on insert.
- **Depth is budgeted, not unbounded.** `Pyramid::expand_delta(from, to)` already gives a nested,
  monotone expansion (`view(k)` is a subsequence of `view(k+1)`) — reuse it as the expansion bound so
  a recursive walk costs a declared number of terms, not an exponential number of citations.
- **A citation to a deleted source still verifies.** The digest travels with the statement
  (`memoryfold/src/citation.rs` already stores the quote's hex digest for exactly this), so
  verifiability outlives the WARC.
- **Expansion is content-addressed and memoised.** Two paths to the same citation id produce the
  same subtree; the cache key is the id, so recursion is cheap where it is honest.

## 3. The `.seed` (summary; full format in the memoryfold spec)

A `.seed` is the graph's boot image: pyramid survey level, statement index, per-document offsets,
statement ids and digests, namespace versions, and the WARC pointers (`ArchiveRef` = path, record
id, byte offset, payload length, hex digest). It must be mmap-able and *self-verifying*: load
re-verifies the digests of the summary layer only (the cheap layer), and full verification stays
on demand per citation. A `.seed` that loads without re-verifying its own summary digests is a
cache pretending to be an archive.

## 4. OSINT tie-in: every probe becomes a statement

The OSINT face is the highest-value first adopter because it is already producing uncited claims.

| Probe | Becomes | Citation |
|---|---|---|
| `osint ip <addr>` | statement `(addr, geolocation, value, dataset=webfold.osint.ip)` | the geolocator's HTTP response, archived |
| `osint username <name>` | one statement **per site** `(name, has_account@site, value, dataset=webfold.osint.username)` + one summary statement | the probe response per site |
| `osint phone <number>` | statement `(number, region_candidates, ...)` | the lookup response |
| `sites` / `calibrate` | calibration statements (`first_seen`/`last_seen` on a probe) | — |

Rules: a probe that cannot archive its response must not emit a statement (fail closed); `external
= true` marks anything that came from a third party; `first_seen`/`last_seen` make a stale answer
visible instead of silently current.

## 5. Regulated mapping (detail in the memoryfold spec; summary here)

| Domain | What it demands | Field that satisfies it |
|---|---|---|
| Legal | FRE 902(14) process/system authentication; 106 completeness (no cherry-picked quotes) | content-addressed `id` + `contradicts` edge; a chain you can walk to the capture |
| Medical | 21 CFR 11 audit trail (who/what/when, no silent change) | `dataset`/`origin`/`first_seen`/`last_seen`, append-only statements |
| EU AI Act | Art. 12 logging, Annex IV technical documentation | the whole graph exportable as the log; `.seed` is a re-bootable copy |
| Aerospace | DO-178C/DO-254 configuration + verification evidence | digests + `derived_from` chains: every derived artifact names its inputs |

**Non-negotiable, stated once:** the substrate *proves*; the model *ranks*. No accuracy claim about a
model relaxes any row above. A claim that cannot be walked to a byte range in an archive is not a
citation, however confident the model that produced it.

## 6. Tasks (cut into the webfold space)

1. `citation-graph-statement-type` — `webfold::citation` with FtM-shaped `Statement` (content id,
   `canonical_id`, dataset/origin, first_seen/last_seen, value+original_value, prop_type) over the
   existing WARC/ArchiveRef coordinates. No parser, no new ingestion — it consumes the lift.
2. `citation-graph-recursion` — support/contradicts/derived_from edges, cycle rejection at write,
   budgeted expansion reusing `Pyramid::expand_delta`, memoised on the content id.
3. `osint-probes-cite-their-source` — every `osint` probe emits statements with archived responses;
   fail closed when the response cannot be archived; `first_seen`/`last_seen` freshness.
4. `citation-graph-seed-format` — `.seed` boot image + self-verifying summary digest check;
   measured load vs full re-scan.
5. `citation-graph-export` — one-shot export of the whole graph (statements + namespaces + WARC
   pointers) as the Annex IV / 902-style evidence bundle, and a `contradicts` view.

Dependencies: 3 needs 1; 2 needs 1; 4 needs 1; 5 needs 2. Independent of the memoryfold `.seed`
work: 4 shares the format definition with it and must not fork it.