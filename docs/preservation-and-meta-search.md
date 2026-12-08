# Preservation, meta-search, and presentation in Webfold

**Status:** design (`anchor`), researched 2026-11-28; not an implemented service.
**Operately:** `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR` · Orca item 12.

Webfold preserves **discovery records and their observation history**, not copies of
all the works they describe. Webfold's own **LXS3 index is the search engine**.
The Tier 1/2/3 search corpus persists indexes, compact excerpts, and provenance
through `iotadb::Lorelake` / `s3_loop` on object storage (Garage, RustFS, R2, or
Wasabi). **No raw HTML, page snapshots, WARC bodies, PDFs, repository clones,
model weights, or dataset payloads enter this corpus.** A permissive payload
licence does not change that storage decision.

The owner's intent is “making our own preservation / meta search & presentation
software.” Here, *meta-search* means one local query over discovery records from
several sources, with source-aware identity and provenance. It does not mean
installing SearXNG or delegating our engine to an external search service.
External query providers may be explicit bring-your-own-key additions, disabled
by default and labelled separately; they are not required to search our corpus.

## 1. Scope and grounding

This PR changes documentation only: no crates, dependency changes, schemas,
migrations, harvesters, endpoints, or GUI implementation. All contracts and
limits below are proposals; future task gates must establish their correctness.

Local grounding at Webfold `08157a921cf6b228befa4da1e9d3f5b9d1aada1c`:

- [Architecture](../ARCHITECTURE.md) and [extraction](EXTRACTION-PIPELINE.md)
  separate transient acquisition from conversion; an HTML converter is not an
  OAI-PMH XML or Hub/GitHub JSON parser.
- [`src/search/api.rs`](../src/search/api.rs) implements query-time arXiv Atom
  search, **not** incremental OAI-PMH harvesting or version preservation.
- [`src/crawl_index.rs`](../src/crawl_index.rs), `PageNode`, currently carries
  Markdown and an optional WARC `ArchiveRef`. That is not the proposed compact
  record and must not be reused as a requirement to save a WARC. Its
  rights-governed-host rule already distinguishes “map facts” from stored text.
- [Search roadmap](SEARCH-ROADMAP.md) identifies the document/version/provenance
  gap and the Lorelake substrate. [Search-track reconciliation](https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-engine/SEARCH-TRACKS-RECONCILIATION-2026-11-24.md)
  distinguishes local LXS3 retrieval from upstream search providers.
- [Lake runbook](dag/sre/runbook-lake-durability.md) describes chunks, manifests,
  refs, and conditional publication. It is an integration pointer, **not current
  proof** of atomicity or a durability SLA for every S3-compatible backend.
- Older [arXiv pipeline](dag/planning/arxiv-corpus-pipeline.md) and
  [retrieval-lane](RETRIEVAL-LANES.md) proposals mention retained bodies, full
  extracted text, WARC evidence, and the old arXiv OAI URL. Those choices are
  **not adopted here**; the owner-decided compact-corpus constraint above governs
  this design. Historical scale, timing, and performance claims are not reused.

## 2. Source matrix

A “source” below is a discovery authority, not a blanket licence grant. Admission
tracks **metadata reuse**, **excerpt display**, and **payload reuse** separately.
Public access and an API token do not confer off-platform republication rights.
Unknown text rights mean identifiers/factual links only, no excerpt or postings
from refused text; unresolved rights to even those fields block admission.
Licence assertions are stored with scope, source, and observation date, not
inferred solely from a repository's licence badge. This is an engineering
admission policy, not a legal opinion.

| Source | Protocol and harvestable discovery data | Metadata versus payload rights / limits | Rate and coverage limits |
|---|---|---|---|
| **arXiv** | OAI-PMH 2.0 at **`https://oaipmh.arxiv.org/oai`**, not the historical `export.arxiv.org/oai2`. Latest article record; identifiers, title, abstract, authors, categories, DOI/journal references, creation/update and licence fields as available. `arXivRaw` also describes version history; this is not a separate downloadable record for every historical version. [arXiv OAI notes](https://info.arxiv.org/help/oa/index.html). | Descriptive metadata, explicitly including abstracts, is **CC0** under [API terms](https://info.arxiv.org/help/api/tou.html). E-print rights are separate and may differ by version; free viewing is not redistribution permission ([licences](https://info.arxiv.org/help/license/index.html)). We retain a bounded abstract excerpt and metadata, not PDF/TeX/full text. | API terms require **one request per three seconds, one connection**, across all our machines for legacy APIs including OAI-PMH. Respect slower server instructions. Metadata is announced nightly with other edits possible. Tokens expire daily under the documented 2025 rewrite. Datestamp is metadata modification, **not submission date**. |
| **OpenArchives / OAI-PMH providers** | Open Archives Initiative supplies a **protocol, tools, validator, and historical provider discovery data**, not a corpus endpoint containing everyone's records. Harvest each approved repository's own base URL using the six verbs below; formats/sets vary. [Provider notice](https://www.openarchives.org/Register/BrowseSites), [historical discovery notice](https://www.openarchives.org/Register/ListFriends), [tools](https://www.openarchives.org/pmh/tools/). | OAI-PMH grants **no universal metadata or payload licence**; records can carry rights/provenance in `about` ([spec §2.5](https://www.openarchives.org/OAI/openarchivesprotocol.html#Record)). Review repository policy and field/record rights. Unknown descriptive-text rights: factual-map-only or reject. Linked files remain upstream even when openly licensed. | **No protocol-wide numeric quota.** Configure each origin's approved budget; default Webfold policy is one connection and at least three seconds between requests until reviewed, not a promise of provider permission. Honour HTTP 503 `Retry-After` ([§3.1.2.2](https://www.openarchives.org/OAI/openarchivesprotocol.html#StatusCodes)); extensions may return 429. Discovery lists are historical, not a completeness guarantee. |
| **Hugging Face Hub** | **API-poll connector, not OAI-PMH.** Public model/dataset/Space listings and detail APIs provide repo identity, SHA/revision, timestamps, tags/tasks, card metadata, access flags, and licence declarations; optional bounded card excerpt only when admitted. [Hub API guide](https://huggingface.co/docs/hub/api), [client source](https://github.com/huggingface/huggingface_hub/blob/main/src/huggingface_hub/hf_api.py) (`list_models`, `list_datasets`, `list_spaces`, detail calls). No published OAI endpoint in these references. | [Terms, “Your Content”](https://huggingface.co/terms-of-service) distinguish public-service functionality from content licences; [licence declarations](https://huggingface.co/docs/hub/repositories-licenses) vary and may be custom. Card text, model weights, and underlying datasets need not share rights. Do not treat a model licence as a dataset/card licence. No private/gated material, access-request data, weights, dataset rows, or Space code in this public corpus. | [Published quotas](https://huggingface.co/docs/hub/rate-limits): per **five-minute window**, API anonymous **500/IP**, free authenticated **1,000**, PRO **2,500**; anonymous/free values may change. Resolvers/pages have separate budgets, not extra API quota. Pace from `RateLimit` / `RateLimit-Policy`; 429 backs off. Sorted/paginated listings are not a transactional changelog. |
| **GitHub** | **API-poll connector, not OAI-PMH.** REST repository metadata (numeric/node ID, current name/URL, description, topics, licence assertion, dates), releases/tags and referenced commit SHAs; bounded README/release-note excerpt only if separately admitted. [Repositories](https://docs.github.com/en/rest/repos/repos), [commits](https://docs.github.com/en/rest/commits/commits), [search](https://docs.github.com/en/rest/search/search). No published OAI endpoint in these references. | [ToS §D.5 and §H](https://docs.github.com/en/site-policy/github-terms/github-terms-of-service) do not turn public view/fork permission into an unrestricted off-platform redistribution licence; [licensing guide](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/licensing-a-repository) says default copyright applies without a licence. Store admitted factual discovery fields; descriptions/README/release prose need an applicable reuse basis. Respect [acceptable-use/privacy rules](https://docs.github.com/en/site-policy/acceptable-use-policies/github-acceptable-use-policies); no account-email harvesting, issues/comments, private repositories, clones, blobs, or release binaries. | [REST quotas](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api): **60/hour/IP** unauthenticated, normally **5,000/hour/user** authenticated; app/enterprise buckets differ. [Search](https://docs.github.com/en/rest/search/search#rate-limit): normally **30/min** authenticated, **10/min** unauthenticated; code search **10/min**, authenticated. Search returns at most **1,000/query** and can report `incomplete_results`; it cannot certify all of GitHub. Follow response quota/reset headers, 403/429 and secondary limits. |

### 2.1 Validation, registration, and discovery: a material source discrepancy

The supplied [tool table](https://www.openarchives.org/pmh/tools/) still calls its
link “Data Provider Validation and Registration.” The fetched
[validation form](https://www.openarchives.org/Register/ValidateSite) says
**registration ended 2025-07-18**, requires the exact `Identify.baseURL`, and
sends confirmation to `Identify.adminEmail` so only the repository administrator
can request validation. We must not submit someone else's endpoint for them.
The [provider notice](https://www.openarchives.org/Register/BrowseSites) likewise
says validation remains supported and registration is discontinued.

However, the fetched [ListFriends notice](https://www.openarchives.org/Register/ListFriends)
says the **validation service** was discontinued on that date and links a static
2025-10-08 dump. These official pages contradict one another about validation
availability. **Observed:** the form and notices were reachable, not that a
validation transaction works. **Not checked:** end-to-end validator operation;
confirm with OAI administrators before promising it. Registration is not a launch
step. Treat historical URLs as candidates requiring fresh `Identify`, rights,
egress, and contact review; not as a live registry or a licence allowlist.

## 3. What “preserve” means

### 3.1 Identity and exact retained record

A **work** is a source-scoped discovery identity; an **observation** is an
immutable admitted snapshot. Neither is necessarily a publication version.
Keep source assertions separate even if two sources claim the same DOI. A
reversible, attributed identity edge can join them for presentation; title
similarity alone cannot merge them.

The following is a logical record contract, **not a schema migration in this PR**.
All optional/unknown values stay explicit; never invent dates, licences, or SHAs.

| Part | Retained fields and meaning |
|---|---|
| Identity | `source_id`, source base URL/API authority, `native_id`, `work_id`, work type; asserted DOI/arXiv/PID aliases and source URLs. OAI key includes repository identity + item identifier; format belongs to the observation. HF key includes repo type + namespace/name, plus stable upstream ID if supplied; a rename without a stable ID needs an explicit alias, not a guessed merge. GitHub numeric repo ID survives name/owner changes. |
| Version and dates | Upstream version/revision if known (arXiv vN assertion, HF full commit SHA, GitHub referenced commit SHA/release identity); `source_modified_at`, OAI header datestamp and granularity, declared publication date, **local** `observed_at`, and source `responseDate`/HTTP Date separately. No equality is assumed between these clocks. Missing version means “metadata observation,” not “v1.” |
| Discovery metadata | Bounded admitted title, creators, subjects/tags, type, identifiers, external links and licence/access assertions, each with source-field attribution. Descriptive prose goes into the excerpt rather than an unbounded duplicate body field. |
| Excerpt | At most **2,048 UTF-8 bytes** of admitted plain-text abstract/description/card/README/release prose; source field/path, revision, extraction/normalization version, truncation marker, and byte range **in normalized field text**, not fictitious page coordinates. Empty with reason when forbidden/unavailable. No successive disjoint snippets to reconstruct a document. |
| Provenance | Sanitized request endpoint/selection, final authority, status, observed content type/length, provider record/header fields, upstream `about` provenance when supplied, connector build/config-policy IDs, rights basis and its scope/date, parent observation hash, lake commit reference, and index generation. Each upstream hop is marked “provider-asserted”; each local transform “Webfold-derived.” Never persist credentials, cookies, signed URLs, or request authorization. |
| Hashes | Algorithm-labelled **SHA-256 of the decompressed HTTP entity body** seen transiently, with byte count and record selector (OAI item identifier + format; JSON object ID) when that response contains multiple records. Separately hash deterministic serialized **retained** snapshot bytes, excluding its own digest, lake commit reference, and index-generation back-references; store those references in the publication manifest. These hashes have different meanings. |
| Index reference | LXS3 generation/segment digest and document key mapping to `work_id` + observation hash; indexed field list, tokenizer version, field lengths/truncation. For these connectors, index only admitted discovery fields and excerpt, **not** hidden full README/PDF/HTML text. Current active observation is searchable by default; history is explicitly selectable. |
| Lifecycle | `active`, `source_deleted`, `unavailable`, `rights_suppressed`, or `purged`; reason, scope, last successful check and successor/retraction reference. A deleted OAI format does not by itself delete every format/work. |

Proposed resource limits: normalized metadata ≤32 KiB, one retained snapshot
≤64 KiB including excerpt/provenance, ≤64 provenance hops, and parser nesting
≤64. An oversized record fails explicitly; do not silently truncate identifiers
or provenance. Excerpt truncation is allowed and labelled. Histories are separate
paginated observations, not a growing array inside every record. Fetches impose
streaming compressed **and expanded** byte limits (initial per-response budget
8 MiB), deadline, and record-count limits before allocation; provider-specific
page sizing or date-window splitting must fit that budget. If a provider's
minimum page cannot fit, surface unsupported capacity rather than bypass limits.
These are acceptance targets, not measurements of current parsers.

### 3.2 Guarantees, non-guarantees, and deletion

- We can retain **“Webfold recorded this admitted metadata/excerpt, attributed to
  this source, with observation time T”**, and check its stored fixity against a
  trusted published digest. We cannot cryptographically prove an origin served
  it at T from a hash and local clock alone. The upstream response is not signed;
  no external trusted timestamp or attestation is proposed here.
- The transient-response digest can match independently supplied identical bytes
  later. Without those discarded bytes it cannot validate omitted fields,
  reproduce the response, or authenticate its origin. A response-level digest
  does not magically become a per-item byte digest.
- We can reproduce the retained snapshot and its metadata-only indexing inputs
  while its rights and retention policy allow. **We cannot reproduce the page,
  render its historical appearance, recover the paper/model/dataset/code, or
  promise all intermediate upstream versions were observed.** A newly fetched
  page is a new observation, never a reconstruction of the old one.
- Repeated unchanged poll results update bounded operational freshness state;
  they do not manufacture a new publication version. New admitted content,
  revision, rights, or deletion assertions create a new observation. Keep the
  previous observation reachable for citations unless policy requires removal.
- Source withdrawal removes active search results and adds an attributed
  tombstone; a format withdrawal is scoped to that format. For missing records,
  distinguish “not seen in a completed enumeration” from confirmed deletion.
  Authentication failures, 404 ambiguity, incomplete listings and rate limiting
  do not justify a mass-delete operation.
- Legal/privacy removal overrides historical availability: filter search and
  excerpt display immediately; redact/purge the affected snapshots, postings,
  replicas and exports through a tracked lake lifecycle operation. Retain only
  a permitted minimal tombstone; even a hash can require removal. Old generation
  access must obey the current suppression policy. Physical purge and backup
  expiry need an explicit tested retention process, not an “immutable means
  undeletable” promise. A purged citation reports that state rather than lying
  about continued byte availability.

### 3.3 Borrowing OCFL without archiving payloads

[OCFL 1.1 §3](https://ocfl.io/1.1/spec/#object-spec) defines versioned objects;
[§3.4](https://ocfl.io/1.1/spec/#digests),
[§3.5.2–3](https://ocfl.io/1.1/spec/#manifest), and
[§3.6–3.7](https://ocfl.io/1.1/spec/#inventory-digest) describe digest mapping,
version states, and inventory fixity. This supports content-addressed identity,
deduplication, and validation of **stored bytes**. It does not itself supply
replication, authenticity, trusted timestamps, or a guarantee against data loss.
The optional extra [fixity block (§3.5.4)](https://ocfl.io/1.1/spec/#fixity) is
not the only place OCFL uses hashes.

Our preservation object is **the discovery record**, not the externally linked
work. Borrow explicit version inventories, logical identities, immutable
snapshot digests, and fixity audits; implement storage in Lorelake, not a second
OCFL repository next to it. A metadata/excerpt-only OCFL export could be valid
if its actual content files were `record.json`, `excerpt.txt`, and provenance,
and all declared digests resolved to retained bytes. An external PDF digest/URL
belongs in descriptive metadata, **not** an inventory manifest pretending the
missing PDF exists. Such export is deferred; our native Lorelake layout is
**OCFL-inspired, not OCFL-conformant**. Rebuildability covers retained discovery
objects, never the absent upstream works.

## 4. Connector architecture

### 4.1 One interface, two implementation families

Proposed logical interface (names are explanatory, not a new runtime API here):

```text
Harvester.describe(source_policy) -> capabilities | refusal
Harvester.pull(checkpoint, budget) -> Page<ObservationCandidate>, next | error
admit(candidate, rights_policy)   -> retained_snapshot | facts_only | refusal
publish(page, prior_generation)  -> committed_generation | conflict | error
```

The two families are **OAI-PMH pull** and **API-poll**; the latter has separate
HF and GitHub adapters. The interface must not flatten their cursor semantics
into a supposed universal modification timestamp. A checkpoint contains source,
selection/config hash, family-specific cursor/window state, capability snapshot,
last **committed** page and completed window, never an in-memory-only watermark.
Changing source identity, metadataPrefix, set, visibility, or rights policy
invalidates the relevant checkpoint and schedules an explicit reconciliation.

### 4.2 OAI-PMH pull contract

The [OAI-PMH 2.0 spec §4](https://www.openarchives.org/OAI/openarchivesprotocol.html#ProtocolMessages)
defines **exactly six verbs**:

| Verb / spec section | Use in Webfold |
|---|---|
| [`Identify` (§4.2)](https://www.openarchives.org/OAI/openarchivesprotocol.html#Identify) | Discover canonical base URL, protocol version, earliestDatestamp, granularity, deletedRecord policy and repository descriptions. |
| [`ListMetadataFormats` (§4.4)](https://www.openarchives.org/OAI/openarchivesprotocol.html#ListMetadataFormats) | Select an explicitly supported prefix + namespace/schema mapping; do not guess from a prefix name alone. |
| [`ListSets` (§4.6)](https://www.openarchives.org/OAI/openarchivesprotocol.html#ListSets) | Discover optional groupings; `noSetHierarchy` is a capability result, not a broken repository. |
| [`ListIdentifiers` (§4.3)](https://www.openarchives.org/OAI/openarchivesprotocol.html#ListIdentifiers) | Header-only reconciliation, including deleted headers if supplied; no content fetched through linked URLs. |
| [`ListRecords` (§4.5)](https://www.openarchives.org/OAI/openarchivesprotocol.html#ListRecords) | Bootstrap and incrementally harvest metadata with `metadataPrefix`, optional date bounds and set. |
| [`GetRecord` (§4.1)](https://www.openarchives.org/OAI/openarchivesprotocol.html#GetRecord) | Targeted refresh/repair by item identifier and prefix; not a historical-version retrieval API. |

1. **Formats and sets.** Unqualified Dublin Core, **`oai_dc`**, is mandatory
   ([§3.4](https://www.openarchives.org/OAI/openarchivesprotocol.html#MetadataNamespaces));
   richer formats are optional and require explicit crosswalks. Prefer arXiv's
   `arXivRaw` for asserted history and `arXiv` for its structured discovery fields
   where supported; retain prefix/namespace and field attribution, not parallel
   duplicate records treated as different papers. Sets are optional, can overlap,
   and need not cover every item: harvesting every set is **not** a complete
   repository harvest ([§2.6](https://www.openarchives.org/OAI/openarchivesprotocol.html#Set)).
2. **Bootstrap and incremental windows.** Bootstrap without a date filter, or
   from `earliestDatestamp`. Then use inclusive `from`/`until` bounds
   ([§2.7.1](https://www.openarchives.org/OAI/openarchivesprotocol.html#SelectiveHarvestingandDatestamps)).
   Day granularity `YYYY-MM-DD` is mandatory; second granularity
   `YYYY-MM-DDThh:mm:ssZ` optional, and both bounds must have the same supported
   granularity ([§3.3.1](https://www.openarchives.org/OAI/openarchivesprotocol.html#DatestampsRequests)).
   Reuse the prior completed boundary inclusively, with at least one supported
   granule of overlap; deduplicate observations. Generic providers use bounded
   windows derived from server response time, not client clock or submission date.
   **arXiv profile:** follow its documented open-ended incremental request,
   `from` based on the previous harvest's server response date, no `until`; only
   advance that boundary after the entire list completes. Persist that mode
   distinctly rather than pretending it was a closed-window snapshot.
3. **Resumption.** Treat tokens as opaque and URL-encode them. Continuations
   carry only the verb and `resumptionToken`, not the original filters. Persist
   original selection separately. Continue until an empty terminal token (or a
   complete unpaginated response); optional expirationDate/cursor/completeListSize
   are not progress authorities. Lists need not be date-sorted
   ([§3.5](https://www.openarchives.org/OAI/openarchivesprotocol.html#FlowControl)).
   Reissue the latest unexpired token after a retryable failure; expired or
   `badResumptionToken` restarts the original window with deduplication, **never**
   increments an offset or skips a day. Token idempotency is qualified when the
   repository changes ([§3.5.1](https://www.openarchives.org/OAI/openarchivesprotocol.html#Idempotency)).
4. **Deletion.** `deletedRecord` is `no`, `transient`, or `persistent`
   ([§2.5.1](https://www.openarchives.org/OAI/openarchivesprotocol.html#DeletedRecords)).
   Deleted headers lack metadata/about; preserve the tombstone without demanding
   a description. Incremental polling alone cannot detect all deletions for
   `no`/`transient`: periodically enumerate identifiers within the identical
   visibility/selection scope, mark uncertain absence, and confirm before removal.
   A set-membership change is not necessarily work deletion.
5. **Failures and provenance.** Parse OAI errors even on HTTP 200
   ([§3.6](https://www.openarchives.org/OAI/openarchivesprotocol.html#ErrorConditions)).
   `noRecordsMatch` completes an empty selection; malformed XML, unsupported
   format, or a failed page does not. Preserve admitted upstream `about` lineage
   with its asserted status ([record §2.5](https://www.openarchives.org/OAI/openarchivesprotocol.html#Record),
   [provenance guidelines](https://www.openarchives.org/OAI/2.0/guidelines-provenance.htm)).
   Disable DTD/entity expansion and remote schema fetches; schema URLs are data,
   not authority to make network calls.

**Observed endpoint evidence:** the fetched arXiv
[`Identify`](https://oaipmh.arxiv.org/oai?verb=Identify) response advertised
`persistent`, day granularity, and earliestDatestamp `2005-09-16`; its own
`responseDate` was **2026-11-12**, not our research time.
[`ListMetadataFormats`](https://oaipmh.arxiv.org/oai?verb=ListMetadataFormats)
advertised `oai_dc`, `arXiv`, `arXivOld`, `arXivRaw` and carried responseDate
2026-11-24. These may be cached responses, not proof of present freshness. Probe
capabilities at ingestion and record source/local times independently.

### 4.3 API-poll adapters

**HF:** enumerate approved public model/dataset/Space scopes using paginated
list APIs, request explicit needed fields (`sha`, `lastModified`, tags/card
metadata), and refresh a changed repo at its resolved SHA. Use observed upstream
identity and revision, not a moving `main` URL, for excerpts. The referenced
client maps `sort=last_modified` to `lastModified` and paginates; that is **not**
an OAI-style `from`/`until` guarantee. Maintain a sliding look-back and periodic
full enumeration of the approved scope; ties/reordering must not skip records.
Do not infer deletion from the current top page. Authenticated access must not
accidentally widen the public corpus to private/gated content.

**GitHub:** discover bounded approved scopes (organizations, seed repos, or
explicit search partitions), then poll repository/release/commit APIs by stable
repo ID. Follow documented pagination, use conditional requests with ETags where
supported ([best practices](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api)),
and treat 304 as freshness, not a new version. Store resolved SHAs, not a
mutable branch/tag name as content identity. Reconcile rename/transfer, release
edits and force-pushes as source assertions; never assume `pushed_at` captures
all metadata changes. Search partitions reaching 1,000 results or
`incomplete_results=true` remain **incomplete** until refined; if refinement
cannot finish, expose partial coverage rather than claiming a full harvest.
Neither adapter guarantees complete public-host coverage or detection of every
intermediate version. Deleted/private/not-authorized results remain distinct
from confirmed withdrawal.

Both adapters share per-authority/credential budgets across workers, backoff,
rights admission, bounded parsing and commit handling, but not pagination
algorithms. No token rotation or extra machines to evade a quota.

### 4.4 Publication and serving without raw HTML

```text
OAI XML / API JSON / permitted bounded text (transient, bounded memory)
  -> entity digest + parse -> source-specific candidate + asserted provenance
  -> rights/access admission -> normalized snapshot + compact excerpt
  -> LXS3 posting delta + identity/version/lifecycle mappings
  -> iotadb::Lorelake staged chunks + generation manifest
  -> s3_loop publication on approved object backend
  -> one committed generation: index + records + checkpoint
  -> Webfold local retrieval -> version-aware citation and GUI
```

No durable raw-response queue, debug-body log, dead-letter payload, browser
cache, or full extracted-text sidecar may bypass admission. Errors retain
sanitized diagnostics and digests only. An interrupted process may have to
refetch; that is intentional. Checkpoints may contain opaque continuation tokens
in restricted operational storage, but public provenance/logs show redacted
selections, not token values.

New persistence belongs in **iotaDB/Lorelake**, with Webfold adapters calling it;
no home-grown Webfold row store or second object-storage SDK. The generation
manifest binds snapshot digests, LXS3 segments/doc mappings, lifecycle overlay,
and the next checkpoint. Advance it only after all referenced chunks are
available and checked. Publish the ref conditionally against the prior ref;
a conflict is merge/retry-or-fail, never a silent overwrite. Crash before ref
publication leaves the old generation readable and the old checkpoint active;
replay must be idempotent. Readers pin a generation and fail closed on missing
or corrupt objects rather than serving an index with mismatched citations.

These are **required integration semantics**, not a claim that an existing
Lorelake call atomically updates every face today. Verify the actual pinned
`commit_indexed` / `append_indexed` / artifact and `s3_loop` interfaces in the
storage task. Reject a production backend/configuration that cannot demonstrate
conditional-ref semantics and read-after-publish visibility; do not accept a
runbook's last-writer-wins fallback as equivalent. Garage/RustFS/R2/Wasabi are
candidate substrates, not a declaration of identical behaviour. Fixity audits
and restore drills cover retained artifacts; replication, backup retention,
recovery objectives and measured capacity need separate operational evidence.

Network controls apply to connectors too: approved HTTP(S) authorities, DNS and
redirect checks at connection time, no loopback/private/cloud-metadata targets,
no forwarded secrets across origins. Pagination links, OAI base URLs, metadata
links and schema references are untrusted. Metadata links are displayed, not
automatically fetched. Bound retries (initial policy: five attempts per page,
then pause without checkpoint advance) and honour a longer server backoff.

## 5. Presentation and citation resolution

A result card says **“Metadata preserved; original content not stored.”** It
shows source, title/identifier, type, upstream version if asserted, last
successful observation time, licence scope, freshness/coverage state, and a
labelled truncated excerpt or “excerpt unavailable: rights unknown.” It must not
present an upstream PDF/model/code link as a locally preserved download.

The record page provides:

- **Timeline:** separate tracks for upstream version assertions and Webfold
  observations. A referenced arXiv v1 which we never observed is “reported by
  source; no retained v1 excerpt,” not a fabricated historical capture.
- **Provenance:** origin and any intermediary, provider assertions versus local
  transforms, both clocks, rights decisions, retained/response hash distinction,
  connector build and committed generation. A fixity badge describes local byte
  verification, not certification of the paper's truth or origin timestamp.
- **Index contents:** list admitted indexed fields and truncation, active versus
  historical visibility and index generation. Explicitly state no full page,
  PDF, code repository, model weights, dataset rows, layout, or missing versions.
  Highlight only matches actually present in the retained excerpt; no invented
  passage or phrase-match claim from non-positional postings.
- **Availability:** source deleted, inaccessible, suppressed, purged or stale;
  upstream availability can differ from retained-record availability. Historical
  local metadata may remain accessible without remaining in default search.

Proposed citation form (route contract, not an endpoint delivered here):
`/preserved/<work-id>/observations/<retained-sha256>` resolves the **fixed admitted
snapshot**, after current access/suppression checks. A citation includes title,
authors if admitted, source identifier and asserted version, local observed-at,
retained hash, and “metadata/excerpt only.” The mutable `/preserved/<work-id>`
page resolves the latest admitted observation, but is never silently substituted
for an immutable citation. Unknown IDs return not-found; purged/suppressed IDs
return a policy-appropriate tombstone (without leaking removed/private facts).
A missing/corrupt lake object is a service-integrity error, **not** a redirect to
today's upstream page. “Open original” is a separate, labelled outbound link,
preferably a version-pinned arXiv/HF/GitHub URL where the upstream supports it.
DOI/Handle resolution refers to the upstream work; our observation URL does not
mint a new DOI or imply we own its authoritative persistent identifier.

## 6. Precedents: take the model, not a replacement stack

Project descriptions below are read-source evidence (`anchor`), not a benchmark
or an interoperability test. The [OAI tool list](https://www.openarchives.org/pmh/tools/)
itself disclaims correctness guarantees; old stack descriptions do not establish
current maintenance or suitability.

| Precedent / what it actually is | Take | Reject / reason |
|---|---|---|
| [rocfl](https://github.com/pwinckles/rocfl), Rust OCFL filesystem/S3 repository CLI/library, supports OCFL 1.0/1.1; its README describes staging and limited lock protection. | Inventory/version vocabulary and an independent validator for a future OCFL export. | No parallel rocfl S3 repository or new dependency now; Lorelake owns persistence. Its locks are not our distributed transaction proof. |
| [mocfl](https://github.com/diaryx-org/mocfl), minimal embedded Rust **OCFL object** implementation, not a storage-root/remote-store manager. | Explicit complete version state, digest deduplication, caller-supplied timestamps and honest validation boundaries. | README excludes S3, staging, locking/concurrent writers; reports SHA-512 deep-validation and fixture-coverage gaps. Do not sell it as a complete durable repository or assume its validator proves all OCFL conformance. |
| [DSpace](https://github.com/DSpace/DSpace), institutional repository with described items, bundles/bitstreams, item versions and persistent-identifier services; its own OAI-PMH **data-provider** module exposes repository metadata. | Work/observation separation, field crosswalks, version relations, and pointers to upstream PIDs. | No deposit/workflow suite, bitstream custody, PostgreSQL/Solr/Java stack, or DSpace as search engine. We are not taking responsibility for preserving upstream files. |
| [InvenioRDM / invenio-app-rdm](https://github.com/inveniosoftware/invenio-app-rdm), research-data repository application: DataCite-aligned records, files, access states, concept/version PIDs and OAI-PMH **data provider** over its records. | Concept-versus-version identity, explicit access/tombstone state, scoped licence metadata and provenance presentation. | No replacement RDM platform, file deposit/download service, or new DOI-registration authority. Its documented OAI deletion policy is `no`; do not assume every institutional provider supplies persistent tombstones. |
| [Arc](https://sourceforge.net/projects/oaiarc/), tool-list description: Java OAI-PMH **harvester + federated metadata search/UI + provider layer**. | The end-to-end harvest → local search → presentation pattern. | Not its legacy Servlet/RDBMS engine, UI or an external search dependency; Webfold owns those paths. Implementation/maintenance not audited. |
| [Net::OAI::Harvester](https://metacpan.org/pod/Net::OAI::Harvester), tool-list description: Perl object-oriented **harvester/client** for OAI repositories. | Protocol-shaped client boundary instead of web-page scraping. | Not a Perl runtime dependency or durability layer. The linked documentation returned a JavaScript challenge; implementation details remain **unchecked**, beyond the fetched tool-table description. |
| [PHP OAI-PMH 2.0 Harvester](https://packagist.org/packages/caseyamcl/phpoaipmh), tool-list description: Casey McLaughlin's **harvester** with paginated iteration and Guzzle/cURL transport. | Separate transport from protocol iteration. | Do not hide checkpoint/partial-failure state behind “just iterate”; no PHP dependency. Package page was fetched; implementation not audited. |
| [OAICat](http://www.oclc.org/research/software/oai/cat.shtm), tool-list description: customizable Java Servlet OAI-PMH **data-provider framework**, not a harvester. | Adapter/crosswalk separation for any later outward metadata service. | Not an ingestion engine or a launch dependency. Legacy external target not independently verified; classification comes from the fetched OAI table. |
| [oai-pmh2](https://github.com/opencultureconsulting/oai-pmh2), tool-list description: PHP/SQL standalone OAI-PMH **data provider**, supports formats, sets, deleted records and tokens. | Provider edge cases for future interoperability fixtures. | Not an OAI harvester or a replacement store. No provider deployment in this phase; repository implementation not audited. |

**Repository-model sources:** DSpace's
[`Item`](https://github.com/DSpace/DSpace/blob/7ad52048c3143f161f6cb8ad93b15243aad3913f/dspace-api/src/main/java/org/dspace/content/Item.java),
[`Bitstream`](https://github.com/DSpace/DSpace/blob/7ad52048c3143f161f6cb8ad93b15243aad3913f/dspace-api/src/main/java/org/dspace/content/Bitstream.java),
[`Version`](https://github.com/DSpace/DSpace/blob/7ad52048c3143f161f6cb8ad93b15243aad3913f/dspace-api/src/main/java/org/dspace/versioning/Version.java),
[`IdentifierService`](https://github.com/DSpace/DSpace/blob/7ad52048c3143f161f6cb8ad93b15243aad3913f/dspace-api/src/main/java/org/dspace/identifier/service/IdentifierService.java),
and [`oai.cfg`](https://github.com/DSpace/DSpace/blob/7ad52048c3143f161f6cb8ad93b15243aad3913f/dspace/config/modules/oai.cfg)
were read directly. The [DSpace OAI wiki](https://wiki.lyrasis.org/display/DSDOC8x/OAI)
returned **403**; it is not evidence read for this design. InvenioRDM's
[metadata reference](https://inveniordm.docs.cern.ch/reference/metadata/) describes
`parent.id`, version-specific `id`, external `pids`, files/checksums, and tombstones;
its [OAI reference](https://inveniordm.docs.cern.ch/reference/oai_pmh/) documents
`/oai2d`, default one-minute token validity, 429 throttling, sets and deletion
policy. Its `datacite` prefix is explicitly documented as non-OAI-PMH-2.0-compliant;
prefer `oai_dc`/`oai_datacite` where available, never infer compliance from a name.

An outward Webfold OAI-PMH provider is **deferred**: harvesting is not serving.
It would need its own format/rights/deletion contract and conformance gate, and
could only expose admitted discovery records, not pretend to disseminate the
absent bitstreams. No repository deposit system is needed for this phase.

## 7. Task breakdown: nine single-worker slices

These are **future tasks**, not implementation claims or additional work in this
PR. Before dispatch, record each in Operately, read current repo instructions and
pinned substrate APIs, and freeze at most **three owned files**. Paths below are
proposed new modules/test targets unless stated otherwise; adjust names before
dispatch if the current tree differs, without enlarging scope. Every gate below
must run through the owning repository's reproducible environment; runtime
changes also run that repository's standard gates at head/base. Time budgets
are initial wall-clock caps for focused gates, not performance claims. Each
mutant must make its gate fail; restore source and require green again.

### P1 — Record, identity and admission contract (Webfold; 1 worker)

- **Own ≤3:** `src/harvest/mod.rs`, `src/lib.rs`, `tests/preservation_contract.rs`.
- **DoD:** typed candidates/snapshots, source-scoped IDs, two hash domains,
  clocks, format-scoped tombstones, bounds and fail-closed rights policy; expose
  the shared interface and deterministic serialization contract, without a store.
- **Gate:** `cargo test --locked --test preservation_contract` (120 s); nominal,
  unknown-rights, UTF-8 boundary, changed format and unchanged-observation cases.
  **Control:** admit a denied excerpt or conflate source/local dates; gate red.
- **Depends:** approved design only; shared registry file owner established here.

### P2 — OAI-PMH pull, arXiv profile (Webfold; 1 worker)

- **Own ≤3:** `src/harvest/oai.rs`, `src/harvest/mod.rs`, `tests/preservation_oai.rs`.
- **DoD:** wire all six verbs, capability/prefix/set handling, opaque-token
  continuation, overlap/restart, generic closed windows and arXiv open-ended mode,
  deleted headers and bounded hostile XML handling on the real connector path.
- **Gate:** `cargo test --locked --test preservation_oai` (180 s); multi-page,
  equal-day updates, expired token, HTTP-200 OAI errors, `no`/`transient` deletion
  and oversized/entity fixtures. **Control:** advance a failed window or disable
  token restart; gate red. Live arXiv smoke must respect the shared 3 s budget.
- **Depends:** P1. Do not claim a full-corpus live harvest from a fixture gate.

### P3 — Hugging Face API-poll adapter (Webfold; 1 worker)

- **Own ≤3:** `src/harvest/hf.rs`, `src/harvest/mod.rs`, `tests/preservation_hf.rs`.
- **DoD:** public repo types, pagination/reordering/ties, SHA-pinned snapshots,
  field-scoped rights, gate/privacy filtering, bounded look-back and completed
  enumeration state; honour quota/reset headers without downloading artifacts.
- **Gate:** `cargo test --locked --test preservation_hf` (120 s); reordered/tied
  listings, changed SHA, 429, rename ambiguity and gated/private transitions.
  **Control:** skip the second page or allow private text; gate red.
- **Depends:** P1; sequence registration after P2 (same `mod.rs` writer).

### P4 — GitHub API-poll adapter (Webfold; 1 worker)

- **Own ≤3:** `src/harvest/github.rs`, `src/harvest/mod.rs`, `tests/preservation_github.rs`.
- **DoD:** stable repo IDs, scoped discovery, ETag/304, releases and resolved
  SHAs, transfers, incomplete-search state, licence-sensitive prose and primary/
  secondary-limit backoff; no clone/blob harvesting or token leakage.
- **Gate:** `cargo test --locked --test preservation_github` (120 s); 1,000 cap,
  incomplete results, 403/429, 304, rename, release edit and unknown-rights cases.
  **Control:** mark a truncated search complete or bypass rights; gate red.
- **Depends:** P1; sequence registration after P3. Own no shared files concurrently.

### P5 — Durable preservation-generation primitive (iotaDB; 1 worker)

- **Own ≤3:** `src/preservation.rs`, its owning module registration file,
  `tests/preservation_publish.rs`; inspect actual Lorelake/s3_loop API first.
- **DoD:** use existing substrate faces/artifacts to publish record/index/
  lifecycle/checkpoint manifest atomically via conditional ref; verify hashes,
  idempotent replay and generation-pinned reads. Add no second store. Implement
  suppression/purge reachability for snapshots and historical generations.
- **Gate:** `cargo test --locked --test preservation_publish` (180 s) against
  real configured object storage, including SIGKILL before/after ref publication,
  concurrent CAS conflict, corrupt/missing chunk and immediate suppression.
  **Control:** advance checkpoint before publication or ignore hash mismatch;
  gate red. Reject unproved backend capabilities rather than downgrade semantics.
- **Depends:** P1's frozen logical contract; can run alongside P2–P4. This slice
  owns any required storage API/schema work as a separate implementation PR.

### P6 — Connector-to-LXS3 publication integration (Webfold; 1 worker)

- **Own ≤3:** `src/harvest/publish.rs`, `src/harvest/mod.rs`, `tests/preservation_ingest.rs`.
- **DoD:** wire all adapters through admission into real P5 publication, index
  admitted fields/excerpts only, bind doc IDs to observation hashes and persist
  resumable checkpoints. Persist no raw response, body log or WARC requirement.
- **Gate:** `cargo test --locked --test preservation_ingest` (180 s); ingest,
  restart and replay multi-page inputs through real lake/index; enumerate stored
  artifacts and reject payload sentinels, duplicates and dangling citations.
  **Control:** leak a raw-body sentinel or commit a checkpoint early; gate red.
- **Depends:** P2–P5; single writer of shared module after connector registration.

### P7 — Native search and immutable citation API (webfold-saas-api; 1 worker)

- **Own ≤3:** preservation route module, existing route-registration module,
  `tests/preservation_api.rs` (freeze exact current paths at dispatch).
- **DoD:** query local LXS3 with source/type/date filters and attributed identity
  edges, active/history separation, generation pinning and current suppression;
  resolve fixed observation citations separately from mutable latest/original.
  No external-provider dependency; optional BYOK results cannot masquerade as
  locally preserved records.
- **Gate:** `cargo test --locked --test preservation_api` (180 s) through real
  handlers/store: cross-source results, rename/DOI ambiguity, fixed citation after
  update, purge, not-found and corrupt-object errors, external calls disabled.
  **Control:** resolve a fixed hash to latest or expose suppressed history; red.
- **Depends:** P6 and the existing API auth/egress boundary; no storage duplication.

### P8 — Record presentation and citation UI (webfold-webgui; 1 worker)

- **Own ≤3:** record/detail component, search-result component,
  preservation browser-test file (freeze exact framework paths at dispatch).
- **DoD:** render §5 via P7: version/observation distinction, provenance clocks,
  rights/truncation, fixed citation, index-content disclosure and honest missing/
  deleted/purged states; accessible controls and escaped untrusted text/URLs.
- **Gate:** owning GUI browser-test command for that test file (180 s; exact
  command fixed after package inspection), using the real P7/store path. Record
  screenshots plus viewport, overflow and accessibility assertions.
  **Control:** switch an immutable citation to latest or hide the metadata-only
  disclosure; assertions red. No fake historical excerpt for unobserved versions.
- **Depends:** P7. No GUI runtime or screenshot is claimed by this design PR.

### P9 — Cross-source acceptance and retention drill (integration; 1 worker)

- **Own ≤3:** `tools/preservation/acceptance.sh`,
  `tools/preservation/scenarios.json`, `docs/preservation-acceptance.md` in Webfold.
- **DoD:** exercise the released connectors → real object store → local search
  → real API/GUI citation path with approved small source scopes; add an update,
  failure/retry, withdrawal and rights purge. Repeat restore/fixity and backend
  capability probes for each production backend before enabling it. Document
  measured retained bytes/record, counts, elapsed time, recovery result and
  source/binary hashes; distinguish upstream outages from partial coverage.
- **Gate:** `bash tools/preservation/acceptance.sh` (600 s, bounded corpus);
  original/source absence must not break a retained metadata citation, while
  missing/corrupt retained bytes must be detected. Verify stored-object inventory
  contains no payload sentinel, and suppressed data is absent from historical
  serving/export paths after the lifecycle drill.
  **Control:** inject corruption, early checkpoint commit and a raw-body canary
  independently; each relevant assertion red, clean restored green.
- **Depends:** P6–P8; accepts only backends actually tested, not all S3 by analogy.

**Release boundary:** completion of this documentation PR approves neither a
runtime rollout nor a new preservation guarantee. The implementation milestone
is P9's measured end-to-end record, with the partial-coverage, fixity, rights,
and non-reproduction limits still visible to users.

## 8. Research evidence and limits

Protocol links above point to spec sections; project links establish precedents,
not correctness of our proposed implementation. All source-matrix policy/quota
numbers are **published limits read on 2026-11-28**, not a load test, SLA, legal
clearance, or immutable provider contract. Source documentation can change;
connectors must record policy versions and obey live response instructions.

Fetched successfully: OAI-PMH 2.0 specification, tool table, validator/provider/
ListFriends notices; arXiv OAI notes, API terms, licence page and two capability
responses; OCFL 1.1 spec; rocfl/mocfl READMEs; DSpace source files/config above;
Invenio app README, metadata/OAI references; HF API guide, client source, ToS,
licence and rate-limit docs; GitHub REST/search/best-practice/ToS/licensing/
acceptable-use docs; PHP harvester package page. No external software was built,
no provider-wide corpus harvested, and no external validator transaction run.

Unavailable references: DSpace OAI wiki **403**; Net::OAI documentation presented
a client challenge; arXiv `/help/metadata.html` **404** (the successful API terms
explicitly define descriptive metadata instead); Invenio `/features/features/`
and `/features/records/` **404** (metadata/OAI references used instead). Claims
requiring those unavailable pages alone were **not checked**, not silently filled
in. The OAI notices' validation-status contradiction is retained in §2.1.
