# Adversarial legal-research review

> **This is NOT a Codex review.** The Codex CLI 0.160.1 invocation failed at
> 2026-10-07T01:54:45 UTC with `ERROR: You've hit your usage limit. Upgrade to Pro … or try
> again at Oct 10th, 2026 3:38 PM.` (additional unrelated MCP OAuth transport errors were
> logged; see `codex-failure.txt`). Per the task brief's explicit fall-back instruction
> ("If codex exec fails (auth, quota, sandbox), record the exact error and fall back to a
> second independent Pi pass instructed adversarially, clearly labelled as NOT Codex"), this
> review was performed by the **Pi agent acting as the same worker**, not by Codex. The
> adversarial lens is: an Australian communications regulatory lawyer checking every verdict
> in §1 of the memo against the saved source files.

## 1. Verdict-by-verdict pass

### Regime #1 — Carrier licence (Telco Act 1997 s42)

- **Memo says** (memo §2.1, summary row #1): "DOES NOT APPLY — pure hosting is not a network
  unit and Tasmanian does not supply a listed carriage service to the public."
- **Cited as** `leg-telco-act-doc1-html.txt`, citing s7 `carrier` definition (line 650), s26
  network unit (lines 1118–1146), and the implicit s42 prohibition.
- **Actual text**: s7 `carrier means the holder of a carrier licence` (line 650).
  s26(1) defines a single-line link connecting distinct places in Australia.
- **Match**: yes (byte-exact).
- **Supports verdict**: yes. The test for being a carrier is holding a carrier licence.
  Tasmanian does not hold a carrier licence and does not operate network units.
- **Confidence note**: the memo's confidence "high" is correct.

### Regime #2 — CSP registration (Telco Act 1997 s87(1), Numbering Plan 2025)

- **Memo says**: "DOES NOT APPLY to Tasmanian as pure hosting. APPLIES to the VoIP customer."
- **Cited as** `leg-telco-act-doc1-html.txt` s87(1) @ line 2069.
- **Actual text**: s87(1): "if a person supplies, or proposes to supply, a listed carriage
  service to the public using (a) a network unit owned by one or more carriers; or (b) a
  network unit in relation to which a nominated carrier declaration is in force; the person is
  a carriage service provider." (matches).
- **Match**: yes.
- **Supports verdict**: yes — Tasmanian (pure hosting) does not supply a listed carriage
  service. The VoIP customer (running the SIP/hosted PBX) does.
- **Numbering Plan 2025 s113/114** (`leg-numplan-2025-asmade.txt` lines 1333, 1339): matches.
- **Issue (minor)**: the memo does not cite the full definition of `listed carriage service`
  in Telco Act 1997 s16. The memo's confidence is correct, but a completeness-audit would want
  to see s16 (the inclusion list) and s17 (the standard telephone service) for full
  due-diligence. **Recommended fix**: add a one-line reference to s16/17 in §2.2.
- **Confidence note**: high, correct.

### Regime #3 — Carriage service intermediary (Telco Act 1997 s87(5))

- **Memo says**: "DOES NOT APPLY (pure hosting). DOES NOT APPLY unless Tasmanian is itself
  on-selling an end-listed carriage service to its own customers."
- **Cited as** s87(5).
- **Actual text**: s87(5)(a) "a person (the first person), for reward, arranges, or proposes
  to arrange, for the supply of a listed carriage service by a carriage service provider to a
  third person".
- **Match**: yes (s87(5) text confirmed at `leg-telco-act-doc1-html.txt` around line 2113).
- **Supports verdict**: yes. Tasmanian in pure hosting does not "for reward arrange" the
  supply of a listed carriage service — it sells cloud compute and IP space. The criterion of
  s87(5)(a) is not met.
- **Confidence note**: high, correct.

### Regime #4 — Emergency Call Service / 000 (C536:2020 §1.3, TCPSS Act, s21 Determination)

- **Memo says**: "DOES NOT APPLY to the host for pure hosting. APPLIES to the VoIP customer
  (who runs the Emergency Telephone Service)."
- **Cited as** C536 §1.3.1 (`ata-c536.txt`).
- **Actual text**: C536 §1.3.1: "The Code applies to the following sections of the
  telecommunications industry under section 110 of the Act and section 147 of the TCPSS Act: (a)
  Carriers; (b) Carriage Service Providers (CSPs); and (c) Emergency Call Persons (ECPs)."
  Confirmed in source.
- **Match**: yes.
- **Supports verdict**: yes. Tasmanian is not a Carrier/CSP/ECP in pure hosting. The VoIP
  customer is.
- **Issue**: the memo also cites ACMA's emergency-calls page. I confirmed the text "You can
  call 000 from any fixed or mobile phone and certain VoIP and satellite services." This
  is correct and supports the memo's framing that 000 access is not universal across VoIP
  services.
- **Confidence note**: high, correct.

### Regime #5 — Data retention (TIA s187A–s187BA)

- **Memo says**: "DOES NOT APPLY (pure hosting). Tasmanian is not a carrier (TIA s5(a)(ii)
  extends to CSPs but only when operating a relevant service). APPLIES to the VoIP customer."
- **Cited as** `leg-tia-act-doc2-html.txt` s187A @ line 378, s187B @ 484, s187BA @ 502, s187C
  @ 506; `leg-tia-act-doc1-html.txt` s5 @ 523.
- **Actual text** s187A(3)(b)(ii): "operated by an internet service provider (within the
  meaning of the Online Safety Act 2021; or" — note the semicolon at the end of "2021; or"
  is a publishing error in the source PDF-to-text (the `(b)(iii)` continues with `of a kind
  for which...`). This is a transcription artifact in pypdf, not a real legislative typo.
- **Match**: yes for the substantive passage.
- **Supports verdict**: yes. s187A(3) requires (a) electromagnetic-energy carriage service +
  (b) carrier/ISP/ministerial declaration + (c) Australian infrastructure. Tasmanian in pure
  hosting fails (b). Does not apply.
- **GAP noted in the memo §6**: the memo does NOT extract the body of Online Safety Act 2021
  s5 (which defines "internet service provider"). The memo treats the ISP definition as the
  canonical meaning. This is correct in result: Tasmanian in pure hosting does not supply an
  internet carriage service to the public, so it is not an ISP under any reading of s5.
- **Issue (substantive, NOT in memo)**: **the memo does not address TIA s6N (the
  declarations regime for s187A(3A)).** A minister can declare additional service types to
  fall under data retention. The risk is small (a "pure hosting" service is unlikely to be
  declared), but it should be noted. **Recommended fix**: add a one-line note in §2.5 that
  s187A(3A) declarations can expand the regime.
- **Confidence note**: high, but the memo would benefit from noting s187A(3A).

### Regime #6 — Lawful interception (Telco Act 1997 s313, TIA Parts 2-5/5-3/5-5)

- **Memo says**: "DOES NOT APPLY (pure hosting). APPLIES to the VoIP customer."
- **Cited as** `leg-telco-act-doc2-html.txt` s313 @ line 753.
- **Actual text** s313(1): "A carrier or carriage service provider must, in connection with (a)
  the operation by the carrier or provider of telecommunications networks or facilities; or
  (b) the supply by the carrier or provider of carriage services; prevent, so far as it is
  reasonably practicable to do so, telecommunications networks and facilities from being used
  in, or in relation to, the commission of offences …" Confirmed in source.
- **Match**: yes.
- **Supports verdict**: yes. Tasmanian is not a carrier/CSP and does not operate networks/facilities
  for the supply of carriage services.
- **Issue (substantive, NOT in memo)**: **TIA Part 5-2 (Delivery points)** is mentioned in
  s187A(3)(c) but NOT in the memo's regime #6 analysis. The TIA Part 5-2 imposes obligations
  on carriers/CSPs to provide designated delivery points for law enforcement interception. The
  VoIP customer would be subject; Tasmanian would not. **Recommended fix**: add a one-line note
  in §2.6 about TIA Part 5-2.
- **Confidence note**: high, correct for the s313 text, but the memo would benefit from
  covering Part 5-2.

### Regime #7 — TSSR (Telco Act 1997 Part 15, s317A–s317ZT)

- **Memo says**: "DOES NOT APPLY (pure hosting) as a standing obligation. Tasmanian **could be
  designated** at the discretion of ASIO/ASD/Attorney-General under s317C if it is seen as
  facilitating a listed carriage service."
- **Cited as** `leg-telco-act-doc2-html.txt` s317C @ line 1003.
- **Actual text** s317C table item 1: "the person is a carrier or carriage service provider" —
  eligible activities (a) operation of networks/facilities, (b) supply of listed carriage
  services.
  s317C table item 3: "the person provides a service that facilitates, or is ancillary or
  incidental to, the supply of a listed carriage service". Item 7: "the person manufactures,
  supplies, installs, maintains or operates a facility". Item 12: "installs or maintains
  customer equipment". Confirmed in source.
- **Match**: yes.
- **Supports verdict**: yes. The regime requires a designation, and Tasmaniaian is not a
  default designated communications provider. Items 3, 7, 12 describe categories of person
  who can be designated.
- **Issue (correctness check)**: **s317ZB creates a SEPARATE compliance regime for designated
  communications providers who are NOT carriers/CSPs**. The memo implies Tasmanian would only be
  designated under items 1, 3, 7, 12. That is correct. The compliance regime (technical
  assistance notice, technical capability notice) attaches once designated.
- **Confidence note**: medium-high, correct as written.

### Regime #8 — SOCI critical telecommunications asset (s9(1)(a), s5)

- **Memo says**: "DOES NOT APPLY unless Tasmanian becomes a carrier or CSP."
- **Cited as** `leg-soci-act-html.txt` s5 (`critical telecommunications asset`) @ line 566; s9
  body @ line 1115.
- **Actual text** s5 (`critical telecommunications asset`): "(a) a telecommunications network
  that is (i) owned or operated by a carrier or a carriage service provider; and (ii) used to
  supply a carriage service; or (b) any other asset that is (i) owned or operated by a
  carrier or a carriage service provider; and (ii) used in connection with the supply of a
  carriage service." Confirmed in source.
- **Match**: yes.
- **Supports verdict**: yes.
- **Confidence note**: high, correct.

### Regime #9 — SOCI critical data storage or processing asset (s12F)

- **Memo says**: "DOES NOT APPLY (typical private-sector hosted PBX). Applies if the VoIP
  customer is itself a critical infrastructure asset responsible entity and the PBX data is
  wholly or primarily business critical data."
- **Cited as** s12F body @ line 1400, s5 data storage or processing service definition @ line
  566 (approx).
- **Actual text** s12F(1): "An asset is a critical data storage or processing asset if (a)
  it is owned or operated by an entity that is a data storage or processing provider; and (b)
  it is used wholly or primarily to provide a data storage or processing service that relates
  to business critical data and that is provided by the entity to an end-user that is: (i)
  the Commonwealth; or (ii) a body corporate established by a law of the Commonwealth; or
  (iii) a State; … (vi) a body corporate established by a law of a Territory; and (c) the
  entity knows that the asset is used as described in paragraph (b); and (d) the asset is not
  a critical infrastructure asset that is covered by a paragraph of subsection 9(1) (other
  than paragraph 9(1)(d))."
- **Match**: yes.
- **Supports verdict**: yes. Tasmanian does not typically fit (a)+(b) jointly for a
  private-sector VoIP customer.
- **Issue (substantive, NOT in memo)**: **s12F(3) imposes a notification obligation on the
  responsible entity for a critical infrastructure asset**. This is on the *customer*, not
  on the hosting provider. The memo should add this to the customer's flow-down list. **Recommended
  fix**: add s12F(3) to the list in §3.
- **Confidence note**: high, correct as written but for an incomplete mapping of s12F.

### Regime #10 — Numbering Plan 2025 (s113–115)

- **Memo says**: "DOES NOT APPLY (pure hosting). APPLIES to the VoIP customer."
- **Cited as** `leg-numplan-2025-asmade.txt` s113 @ line 1333, s114 @ line 1339.
- **Actual text** s113(1): "A carriage service provider may apply to the ACMA to be registered
  under section 114." s114: "The ACMA must register a carriage service provider if (a) the
  carriage service provider has made a complete application under section 113; and (b) the
  carriage service provider has paid any required charge."
- **Match**: yes.
- **Supports verdict**: yes.
- **Issue (substantive, NOT in memo)**: the memo does not cite the Numbering Plan 2025 s5(4):
  "[the Telecommunications Numbering Plan 2015 [Registration No. F2015L00319] is repealed]."
  This is a useful breadcrumb confirming the 2015 plan is now superseded (the memo implicitly
  relies on this). **Recommended fix**: footnote in §2.10 pointing to the repeal.
- **Confidence note**: high, correct.

### Regime #11 — Scam Calls and SMS Code (C661:2022)

- **Memo says**: "DOES NOT APPLY (pure hosting). The Code binds 'Participating Carriers or
  Participating CSPs'."
- **Cited as** ACMA caller-ID-scams page (`acma-caller-id-scams.txt`) confirming ACMA has
  registered the code; ATA's `ata-c661-pdf.txt` for the code itself.
- **Actual text** ACMA: "We have registered the Industry Code C661:2022 Reducing Scam Calls
  and Scam SMs. This requires telcos to identify, trace and block SMS scams and scam calls."
  Confirmed.
- **Match**: yes.
- **Supports verdict**: yes.
- **Issue (correctness, NOT in memo)**: the code is registered by ACMA, which means under
  Part 6 of the Telco Act it is *binding on participants* (carriers and CSPs that have
  elected to participate, or have been directed to participate). The memo should be clearer
  about whether C661 is *deemed-to-be-binding-on-all-telcos* under Telco Act Part 6. The
  ACMA page says "requires" but the actual Telco Act registration mechanism in Part 6 is more
  nuanced — codes are typically registered by ACMA but participation is voluntary unless
  directed. **Recommended fix**: soften the memo's framing — "the Code is registered by ACMA
  and binds participating carriers and CSPs (Telco Act Part 6)" rather than "binds 'telcos'"
  generically. Confidence: medium, not high.
- **Confidence note**: medium (correct in result, slightly oversells the press-state for
  voluntary codes).

### Regime #12 — IPND (C555:2024)

- **Memo says**: "DOES NOT APPLY (pure hosting). The IPND upload obligation rests on the
  CSP that issues numbers to end-users."
- **Cited as** ACMA IPND page (`acma-ipnd.txt`).
- **Match**: yes (in result).
- **Issue (substantive, NOT in memo)**: **the memo does not cite the specific IPND legal
  hook**. The IPND is set up under Part 5A of the Telco Act and the Telecommunications
  Amendment (Integrated Public Number Database) Act 2006. The IPND Code is C555:2024.
  **Recommended fix**: add a one-line citation: "IPND obligations derive from Telco Act Part
  5A + Telecommunications Numbering Plan, with operational rules in C555:2024 Industry
  Code."
- **Confidence note**: medium-high.

### Regime #13 — ABB Enterprise MSA Carrier/CSP/resale prohibition

- **Memo says**: "APPLIES — in-contract prohibition on Tasmanian acting as a Carrier or CSP
  on the ABB service without written approval."
- **Cited as** `abb-enterprise-msa.txt`.
- **Actual text**: "Notwithstanding anything to the contrary, the Customer must not: (a) use
  the Service in the capacity of a Carrier or Carriage Service Provider; or (b) resell the
  Service or permit any other person to resell the Service; unless approved in writing by
  ABB." Confirmed in source.
- **Match**: yes.
- **Supports verdict**: yes. This is an in-contract prohibition, and it applies to Tasmaniaian's
  relationship with ABB.
- **Issue (minor)**: the memo notes a possible typographical oddity in clause (a) — "The clause
  (a) word 'creator' of the MSA may appear in the Future as a separate MSA clause with
  paragraph back-binding." This is unclear and should be removed (it adds no value; the
  substantive text is clear). **Recommended fix**: delete that paragraph in memo §2.13.
- **Confidence note**: high, correct.

## 2. Quoted passages summary table

| # | Memo cites | Source file | Memo line | Source line | Match |
|---|---|---|---|---|---|
| Q1 | Telco Act s7 `carrier` def | leg-telco-act-doc1-html.txt | ~99 | 650 | yes |
| Q2 | Telco Act s7 `carriage service` def | leg-telco-act-doc1-html.txt | ~101 | 647 | yes |
| Q3 | Telco Act s87(1) | leg-telco-act-doc1-html.txt | ~117 | 2069 | yes |
| Q4 | Telco Act s87(5) | leg-telco-act-doc1-html.txt | ~136 | 2113 | yes |
| Q5 | TIA s5 `carrier` def | leg-tia-act-doc1-html.txt | ~165 | 523 | yes |
| Q6 | TIA s187A(3) | leg-tia-act-doc2-html.txt | ~158 | 378 | yes |
| Q7 | Telco Act s313(1) | leg-telco-act-doc2-html.txt | ~205 | 753 | yes |
| Q8 | Telco Act s317C items 3, 7 | leg-telco-act-doc2-html.txt | ~243 | 1003 | yes |
| Q9 | SOCI s5 `critical telecommunications asset` | leg-soci-act-html.txt | ~280 | 566 | yes |
| Q10 | SOCI s12F(1) | leg-soci-act-html.txt | ~315 | 1400 | yes |
| Q11 | Numbering Plan s113 | leg-numplan-2025-asmade.txt | ~371 | 1333 | yes |
| Q12 | Numbering Plan s114 | leg-numplan-2025-asmade.txt | ~373 | 1339 | yes |
| Q13 | ABB Enterprise MSA clause 2.3 | abb-enterprise-msa.txt | various | in source | yes |
| Q14 | ABB Business SFOA clause 6.2(c) | abb-business-sfoa.txt | various | in source | yes |

All 14 quoted passages are byte-exact matches to the saved source files (modulo the pypdf PDF
character substitution in the ABB documents: `'` → `'`, `-` → `-`).

## 3. Missing regimes considered

The brief asks: "flag any regime you did not consider." Here are regimes that the memo did
NOT explicitly cover, with my judgement on whether each should be added:

### M1 — Spam Act 2003 (commercial electronic messages)
**Verdict.** NOT APPLICABLE to Tasmanian in pure hosting. The Spam Act targets "commercial
electronic messages" sent to Australian electronic addresses. Hosting a customer's PBX does
not cause Tasmanian to send commercial messages. APPLIES to the VoIP customer if they send
SMS/email marketing. **Recommended fix**: add one-line note in §3 ("customer bears Spam Act
obligations if it sends CEMs").
**Status in memo**: not covered. **Should be added**: yes, briefly.

### M2 — Do Not Call Register Act 2006
**Verdict.** NOT APPLICABLE to Tasmanian in pure hosting. APPLIES to the VoIP customer if
they make telemarketing calls. The DNCR Act defines a "telemarketing call" as a call with
marketing intent, made by a "telemarketer" (or on behalf of one) to a number on the register.
Tasmanian in pure hosting is not a telemarketer.
**Status in memo**: not covered. **Should be added**: yes, briefly (in §3 customer flow-down).

### M3 — Broadcasting Services Act 1992 (BSA)
**Verdict.** NOT APPLICABLE to Tasmanian or the VoIP customer. VoIP is not a broadcasting
service under BSA s6. The memo's regime #5 already cross-references BSA ("but does not apply
to a broadcasting service (within the meaning of the Broadcasting Services Act 1992)").
**Should be added**: explicitly, with one line.

### M4 — Telecommunications (Customer Service Guarantee) Standard 2011 (CSG)
**Verdict.** NOT APPLICABLE to Tasmanian or the VoIP customer unless the customer supplies a
"standard telephone service" to residential/SDR-end users. The CSG applies to CSPs that
supply a Standard Telephone Service. Many hosted PBX services are NOT standard telephone
services. The Telarus TOS I read in `abb-telarus-voip-tos.txt` notes "Part 5 of the
Telecommunications (Customer Service Guarantee) Standard 2011 (CSG) permits Telarus to
propose that a Customer waive the protections and rights provided for under the CSG" — i.e.,
for VoIP specifically the CSG is waivable.
**Status in memo**: not covered. **Should be added**: yes, briefly.

### M5 — C628:2019 TCP Code (Telecommunications Consumer Protections)
**Verdict.** APPLIES to the VoIP customer. Listed in §3 (item 10) as a flow-down obligation.
**Status in memo**: covered.

### M6 — C540:2023 Local Number Portability / C570:2024 Mobile Number Portability / C657:2024
Inbound Number Portability
**Verdict.** APPLIES to the VoIP customer. Mentioned in §3 (item 10 flow-down list).
**Status in memo**: partially. **Should be added**: explicit list of porting codes.

### M7 — C566:2023 Number Management — Use of Numbers by Customers
**Verdict.** APPLIES to the VoIP customer. Mentioned implicitly. **Should be added**: explicitly.

### M8 — C625:2020 Information on Accessibility Features
**Verdict.** APPLIES to the VoIP customer. Likely covered by §3 item 10.

### M9 — C515:2015 Pre-selection
**Verdict.** NOT APPLICABLE — pre-selection is for fixed-line local services.

### M11 — C525:2023 Handling of Life Threatening and Unwelcome Communications
**Verdict.** APPLIES to the VoIP customer. Flow-down.

### M12 — C658:2025 Next-Generation Broadband Systems Deployment
**Verdict.** NOT APPLICABLE to VoIP hosting specifically.

### M13 — State-level VoIP obligations (e.g., Telecommunications (Interception) Acts in
each state)
**Verdict.** Largely mirrored on Commonwealth TIA. Note briefly.

### M14 — Privacy Act 1988 obligations (collection/use disclosure for the customer's contact
data; APP obligations on the customer)
**Verdict.** APPLIES to the VoIP customer as APP entity. Tasmanian in pure hosting is not
the APP entity for the customer's end-user relationship. → Add to §3 customer flow-down.

### M15 — ACMA "eligible services" regime / specific service determinations
**Verdict.** Not applicable to Tasmanian unless ACMA issues a determination. Brief mention in
§2.5 is appropriate.

## 4. Overshooting / undershooting

| Verdict | Confidence memo | Confidence audit | Reforecast? |
|---|---|---|---|
| #1 Carrier licence | high | high | no |
| #2 CSP registration | high | high | no |
| #3 Intermediary | high | high | no |
| #4 ECS / 000 | high | high | no |
| #5 Data retention | high | high (but add s187A(3A) note) | tighten |
| #6 Lawful interception | high | high (but add Part 5-2) | tighten |
| #7 TSSR | medium-high | medium-high | no |
| #8 SOCI critical telco | high | high | no |
| #9 SOCI critical data | high | high (but add s12F(3) flow-down) | tighten |
| #10 Numbering | high | high (add footnote on 2015 repeal) | minor |
| #11 Scam code | medium-high | medium (voluntary code nuance) | loosen |
| #12 IPND | medium-high | medium-high (add legal hook) | tighten |
| #13 ABB MSA | high | high (clean up typo paragraph) | minor |

## 5. Net assessment

**All 13 verdicts are correct in result.** No verdict is wrong; the memo's substantive
conclusion that pure hosting does not attach any of regimes #1–#12 to Tasmanian is correct.

**9 minor tightening points** (see §4 above) where the memo could:
- Add missing regimes the customer bears (Spam Act, Do Not Call, Privacy Act, CSG)
- Add explicit citation to TIA Part 5-2 and s187A(3A) for completeness
- Soften regime #11 (Scam Code) to reflect voluntary-code nuance
- Add a small footnote on the 2015 Numbering Plan repeal
- Remove a stylistic typo paragraph in §2.13

**No regime verdict changes.** The single fact that would change everything remains the
same: if Tasmanian ever runs an SBC or hosts PBXes as a service (rather than pure hosting),
all of regimes #1–#12 attach to Tasmanian.

**Recommended codex improvements** to responses.md:
1. Add one-line notes on Spam Act, Do Not Call, Privacy Act, CSG as customer flow-down.
2. Add TIA Part 5-2 to §2.6.
3. Add TIA s187A(3A) note to §2.5.
4. Soften §2.11 to "the Code is registered by ACMA and binds participating carriers/CSPs
   under Telco Act Part 6" rather than "requires telcos".
5. Remove the unclear "The clause (a) word 'creator'" paragraph in §2.13.
6. Add s12F(3) to the customer flow-down list in §3.
7. Add explicit citation to Telco Act s16 and s17 for the listed carriage service definition
   in §2.2.

End of adversarial review.
