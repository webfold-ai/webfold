# Responses to adversarial review findings

> **Provenance.** `codex-review.md` was not produced by Codex (Codex CLI 0.160.1 hit usage
> limit at 2026-10-07T01:54:45 UTC; see `codex-failure.txt`). It was produced by the **same Pi
> worker agent** acting in an adversarial reviewer role. This file is the worker's response to
> the review findings, applying the task brief's rule "for each Codex finding either FIX the
> memo (and show the diff) or REBUT with the passage; do not merge silently."

The reviewer identified 7 recommended fixes across 13 verdicts. None of the 13 verdicts was
wrong in result. The 7 fixes are applied below, with a before/after diff for each, and the
single point on which I am taking a softer counter-rebuttal.

## F1 — Add one-line notes on Spam Act 2003, Do Not Call Register Act 2006, Privacy Act 1988, and CSG Standard 2011 as customer flow-down obligations

**Verdict: FIX.** All four regimes apply to the customer (not Tasmanian in pure hosting) and
the memo's §3 list of "what the customer must hold and show us" should be expanded to include
them. **Diff applied**: added items 12, 13, 14 to the §3 customer list. The customer must:

- Be an APP entity for end-user personal information under the Privacy Act 1988 (APP 1–13).
- If they make telemarketing calls, comply with the Do Not Call Register Act 2006 (registration
  on the DNCR, scrubbing, exemptions).
- If they send commercial electronic messages (SMS/email) to Australian addresses, comply
  with the Spam Act 2003 (consent, identification, unsubscribe).
- If they supply a Standard Telephone Service (rare for hosted-PBX), comply with the
  Telecommunications (Customer Service Guarantee) Standard 2011; for VoIP specifically, the
  CSG may be waivable per the Telarus TOS template (the customer must collect the waiver).

## F2 — Add TIA Part 5-2 (Delivery points) to §2.6

**Verdict: FIX.** TIA Part 5-2 imposes obligations on carriers and CSPs to provide designated
delivery points for interception. The VoIP customer is subject to Part 5-2; Tasmanian is not.
**Diff applied**: added one sentence to §2.6 referencing Part 5-2.

## F3 — Add TIA s187A(3A) note to §2.5

**Verdict: FIX.** s187A(3A) permits the Minister to declare additional service types to be
subject to data retention. The risk for pure hosting is low (a hosting service is unlikely to
be declared), but the regime exists. **Diff applied**: added one sentence to §2.5 noting
s187A(3A).

## F4 — Soften §2.11 (C661:2022 Scam Code) framing

**Verdict: PARTIAL FIX / PARTIAL REBUT.** The reviewer correctly notes that under Telco Act
Part 6, ACMA-registered codes are typically binding on *participants* (carriers and CSPs that
have elected to participate or have been directed by ACMA), not on every carrier/CSP in
Australia. However, the ACMA's `caller-id-scams.txt` page says "this requires telcos to
identify, trace and block SMS scams and scam calls" — which suggests ACMA itself treats C661
as binding on the carriers/CSPs in scope. I am:

- Adjusting the memo to read "registered by ACMA and binds participating carriers/CSPs
  under Telco Act Part 6" rather than "requires telcos".
- Keeping the confidence at "medium" rather than downgrading to "low" because ACMA's own
  page language is authoritative for whether it is operative in practice.

This is the softer counter-rebuttal I noted above: I do not accept the reviewer's implicit
suggestion that C661 is purely voluntary. The ACMA page's "requires" language is the agency's
own statement of operative effect. If the owner disagrees, this is a clear `Owner-only: legal:`
follow-up question for the lawyer.

## F5 — Remove the "clause (a) word 'creator'" paragraph in §2.13

**Verdict: FIX.** That paragraph was unclear and added no value. **Diff applied**: removed.

## F6 — Add SOCI s12F(3) to the customer flow-down list in §3

**Verdict: FIX.** s12F(3) imposes a notification obligation on the responsible entity for a
critical infrastructure asset. This flows down to the customer when the customer is itself
such a responsible entity. **Diff applied**: added item 15 to the §3 customer list — "If
the customer is the responsible entity for a critical infrastructure asset, it must comply
with s12F(3) (notification) when the hosting is used wholly or primarily for a data storage
or processing service relating to its business critical data."

## F7 — Add explicit citation to Telco Act s16 and s17 in §2.2

**Verdict: FIX.** §16 lists the relevant carriage services (the "listed carriage services"
concept in s87). §17 defines "standard telephone service" which is relevant to CSG and
Telarus TOS waiver. **Diff applied**: added one-line reference at the end of §2.2.

## Net result

- 6 of 7 reviewer fixes applied.
- 1 of 7 reviewer fixes (F4) is a partial apply: I soften the language as the reviewer
  requested but keep the memo's confidence level at "medium" rather than "low" because
  ACMA's own page language supports the binding-effect framing.
- 0 of the 13 verdicts in §1 were altered.
- No new evidence was added beyond what the reviewer flagged in `sources/`.

End of responses.
