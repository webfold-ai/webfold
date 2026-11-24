# Native duplicate User-Agent repair and residual

The pinned transport client's wire writer unconditionally emits `User-Agent:
bedrock/0.1.0`; `NativeFetcher` also supplied its configured User-Agent in the
serialized header map. A public differential reproduced the exact 400 body when both
fields were sent to macrotellect.com and shkcapital.com, while a single field returned
the original page. HUD's separate response was an HTTP 202 challenge and is not
evidence for this defect.

The direct fetch path now leaves the transport's one default User-Agent in place and
returns a clear error for an explicitly requested custom User-Agent, because the pinned
transport API has no replace/suppress method. The curl proxy route retains its custom
User-Agent support. Direct `extra_headers` entries named `User-Agent` (case-insensitive)
are rejected for the same reason. The robots fetch also no longer adds its own `User-Agent: *`
beside transport's unconditional field. Direct-only option validation happens before
robots lookup or politeness waits, so rejected options cause no network side effects.
This repairs duplicate-field rejection; it does
not resolve the HEADLESS/runtime copy of the defect. The fresh CLI still produces the
same 94-byte error for cases 738 and 742; case 938 produces only UTF-8 BOM plus newline.
A live NativeFetcher probe confirms that the fixed direct fetch path returns HTTP 200
and the original 124-byte / 204-byte JS redirect shells for 738 / 938. The tiered CLI
then escalates these shells to `Browser::goto_async`; `src/headless.rs::fetch_via_transport`
still adds a User-Agent beside transport's unconditional field. That separate code path
needs its own bounded source ownership and verification. No fresh requested body is
claimed. The local wire regression checks exactly one emitted direct field and explicit
UA failure. The control should restore the old direct insertion and observe the
exact-one-field assertion fail, then restore the clean source.

Focused gate: `cargo test --locked --test native_response_review` from the repository
root. Public differential receipts and frozen case receipts are retained beside the
wave artifacts; no frozen input or census file is modified.
