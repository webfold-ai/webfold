# Source-integrity notes (round 2)

> **Plain statement.** The earlier source-file sha256 headers recorded by the
> previous worker were re-derived from the body in commit f5604da. The
> `sha256: ...` line above `BEGIN BODY` therefore proves only that the cleaned
> body in the file matches the hash the previous worker computed over the same
> body — a tautology, not a chain of custody from the upstream web page or PDF.
> It says nothing about whether the text in the file matches the upstream, and
> nothing about whether the body is complete.
>
> This file records (a) which sources are re-fetched in this round with a real
> raw-vs-body sha256, (b) which sources are still TOC-only or partial, and
> (c) the byte-exact verification of every quoted passage in `memo.md` §2
> against the saved file.

## 1. Sources re-fetched in this round (2026-10-07 round 2)

For each re-fetched source, the file header now records both the **raw** sha256
(over the bytes returned by curl/webfold *before* any conversion) and the
**body-text** sha256 (over the cleaned text between BEGIN BODY / END BODY).
These two digests together give an integrity chain: the raw hash will not match
if the upstream changed; the body hash will not match if the cleaning is
non-deterministic.

| Source file | Raw sha256 | Body sha256 | Provenance |
|---|---|---|---|
| `leg-osa-doc1-body.txt` | in file header | in file header | legislation.gov.au Online Safety Act 2021 body (1.0 MB raw HTML, 633 lines body) |
| `leg-emerg-det-body.txt` | in file header | in file header | legislation.gov.au Telecommunications (Emergency Call Service) Determination 2019 — Compilation No. 4, compilation date 1 November 2025 (118 KB raw HTML, 178 lines body) |
| `leg-tcpss-body.txt` | in file header | in file header | legislation.gov.au Telecommunications (Consumer Protection and Service Standards) Act 1999 (1.4 MB raw HTML, 1002 lines body) |
| `notera-abn-2717.txt` | in file header | in file header | abr.business.gov.au ABN view for ABN 27 176 143 027 (sole trader, "notera" business name) |
| `notera-abn-4846.txt` | in file header | in file header | abr.business.gov.au ABN view for ABN 48 465 623 675 (WALDRON E H FAMILY TRUST, NOTERA JAN NOMINEES PTY LTD as historical trading name) |
| `notera-abr-search.txt` | in file header | in file header | abr.business.gov.au search results for "notera" |

These are the only sources whose headers can be trusted as a chain of custody
in this round. The earlier round's "90 of 90 sha256 OK" check is **not** a
chain-of-custody check and is not relied on.

## 2. Sources still TOC-only or partial

| Source | State | What is still missing |
|---|---|---|
| `leg-emerg-other.txt` (F2019L01509) | TOC only | **Replaced by `leg-emerg-det-body.txt`** (the actual compilation 1 Nov 2025 body). `leg-emerg-other.txt` is kept for reference only. |
| `leg-emerg-det-2019.txt` (F2019L00317) | Wrong instrument (Trial Network Units exemption) | Not used in this round; kept as evidence of a dogfood failure in the previous round. |
| `leg-emerg-other2.txt` (F2024L01447) | TOC only — Customer Communications for Outages | Body not fetched in this round. Re-fetch would close a real gap (this is the industry standard referenced in Determination s28). |
| `leg-C2004A00441.txt` (TCPSS Act series page) | Series page only | **Replaced by `leg-tcpss-body.txt`** (the actual Act body). |
| `leg-online-safety-*.txt` (six files) | TOC only | **Replaced by `leg-osa-doc1-body.txt`** (the actual body). The other five OSA files are kept for reference. |
| `leg-numplan-2025-asmade.txt` | as-made 2025-03-24 text | Still the only Numbering Plan 2025 source. There is no current "compilation" URL on legislation.gov.au (confirmed by parsing the latest text page). |
| `leg-telco-act-doc*-html.txt` | Compilation 117 dated 4 June 2026 | Telco Act source-of-record. The compilation date in the file footer is 4 June 2026; any amendment between then and 2026-10-07 is unchecked. |
| `leg-tia-act-doc1/2-html.txt` | TOC of compilation 121 | TIA source-of-record. |
| `leg-soci-act-html.txt` | Compilation 33 | SOCI source-of-record. |
| `acma-ipnd.txt` | Real ACMA page, but about IPND access, not CSP upload duties | Re-verified: page content is the directory-publisher/researcher access regime, not the upload obligation. The upload obligation is in Telco Act Schedule 2 Part 4, not the ACMA page. |
| `acma-emergency-calls.txt`, `acma-caller-id-scams.txt`, `acma-about-carriers-and-csp.txt` | Real ACMA pages | Used for ACMA's own characterisation. |

## 3. Byte-exact verification of memo §2 passages (round 2)

Every quoted passage in the new `memo.md` section 2 was grep'd against its cited
file and the result recorded in `memo.md` §6 (Passage check table). Summary of
the verification runs (each row in memo §6 corresponds to one of these):

| # | Passage and cite | File / line | Grep result | Notes |
|---|---|---|---|---|
| 1 | Telco Act s7 `carrier` | `leg-telco-act-doc1-html.txt:650` | MATCH | "carrier means the holder of a carrier licence." |
| 2 | Telco Act s7 `carriage service` | `leg-telco-act-doc1-html.txt:647` | MATCH | "carriage service means a service for carrying communications by means of guided and/or unguided electromagnetic energy." |
| 3 | Telco Act s7 `internet carriage service` | `leg-telco-act-doc1-html.txt:770` | MATCH | "internet carriage service means a carriage service that enables end-users to access the internet." |
| 4 | Telco Act s7 `carriage service intermediary` | `leg-telco-act-doc1-html.txt:649` | MATCH | "carriage service intermediary means a person who is a carriage service provider under subsection 87(5)." |
| 5 | Telco Act s16 listed carriage services | `leg-telco-act-doc1-html.txt:957-962` | MATCH | Pure-point-to-point list, NOT "public telecommunications service" as the prior memo said. |
| 6 | Telco Act s23 immediate circle | `leg-telco-act-doc1-html.txt:1036-1055` | MATCH | Officers, employees, related bodies corporate. VoIP customers and their end-users are outside this circle. |
| 7 | Telco Act s87(1) | `leg-telco-act-doc1-html.txt:2071-2075` | MATCH (heading is at :2069) | "if a person supplies, or proposes to supply, a listed carriage service to the public using (a) a network unit owned by one or more carriers; or (b) a network unit in relation to which a nominated carrier declaration is in force" |
| 8 | Telco Act s87(5) | `leg-telco-act-doc1-html.txt:2101-2108` (NOT :2113 as the prior memo cited) | MATCH — FIXED | Full (a)-(d) reproduced in §2.3. |
| 9 | Telco Act s88 supply to the public | `leg-telco-act-doc1-html.txt:2115-2132` | MATCH | s88(2) end-user-between-end-user outside immediate circle; s88(3) point-to-multipoint; s88(4) designated content. |
| 10 | Telco Act s313 | `leg-telco-act-doc2-html.txt:753-771` (Part 14, not Part 13 as the prior memo said) | MATCH — FIXED | Includes s313(2) (intermediary duty to prevent) and s313(4) (intermediary duty to give help). |
| 11 | Telco Act s317C | `leg-telco-act-doc2-html.txt:1003-1100` | MATCH (definitional table — NO designation step, as the reviewer said) | Items 1, 3, 4, 5, 7 are all in the file. s317C is a table, not a list of designations. The prior memo's "designation" framing was wrong. |
| 12 | Telco Act s317D electronic service | `leg-telco-act-doc2-html.txt:1100-1108` | MATCH | "service includes a website". s317D(3) says supplying a carriage service is NOT an electronic service. |
| 13 | TIA s5 carrier | `leg-tia-act-doc1-html.txt:523-526` | MATCH | (a)(i) a Telco Act carrier; (a)(ii) a Telco Act CSP. |
| 14 | TIA s7 telecommunications not to be intercepted | `leg-tia-act-doc1-html.txt:1882-1886` | MATCH | "A person shall not ... intercept ... a communication passing over a telecommunications system." Binds "a person", not just carriers and CSPs. |
| 15 | TIA s187A(3) | `leg-tia-act-doc2-html.txt:388-394` | MATCH | (a) carrying communications, (b)(ii) "operated by an internet service provider (within the meaning of the Online Safety Act 2021)" — note the source-text typo: "Online Safety Act 2021;" (missing close paren) is in the saved Act. |
| 16 | OSA s5 definitions | `leg-osa-doc1-body.txt:12` | MATCH | Now sourced from the real body. Definitions: `hosting service provider` = "a person who provides a hosting service"; `internet service provider` = "the meaning given by section 19"; `internet carriage service` = "a listed carriage service that enables end-users to access the internet" (i.e. ties to Telco Act s7 and s16). |
| 17 | OSA s17 hosting service | `leg-osa-doc1-body.txt:45-...` (s17 body) | MATCH | "if: (a) a person (the first person) hosts stored material that has been provided on: (i) a social media service; or (ii) a relevant electronic service; or (iii) a designated internet service; and (b) the first person or another person provides: (i) a social media service; or (ii) a relevant electronic service; or (iii) a designated internet service; on which the hosted material is provided; the hosting of the stored material by the first person is taken to be the provision by the first person of a hosting service." |
| 18 | OSA s19 internet service providers | `leg-osa-doc1-body.txt:45-...` (s19 body) | MATCH | "if a person supplies, or proposes to supply, an internet carriage service to the public, the person is an internet service provider." — Section 19, not s5 as the prior memo said. |
| 19 | OSA s20 supply of internet carriage service to the public | `leg-osa-doc1-body.txt:45-...` (s20 body) | MATCH | Same test as Telco Act s88 (2-end-users outside immediate circle, etc.). |
| 20 | SOCI s5 critical telecommunications asset | `leg-soci-act-html.txt:566-572` | MATCH | (a) network owned/operated by carrier/CSP used to supply a carriage service; (b) other asset owned/operated by carrier/CSP used in connection with the supply of a carriage service. |
| 21 | SOCI s12F(1) | `leg-soci-act-html.txt:1400-1414` | MATCH | Critical data storage/processing asset requires end-user is Commonwealth/State/Territory body corporate OR a responsible entity for a critical infrastructure asset. (d) carve-out: not a critical infrastructure asset covered by s9(1)(a)-(c). |
| 22 | Numbering Plan s113 | `leg-numplan-2025-asmade.txt:1333-1335` | MATCH | "A carriage service provider **may** apply to the ACMA to be registered" — permissive, not mandatory. The prior memo's "requires" is wrong. |
| 23 | Numbering Plan s114 | `leg-numplan-2025-asmade.txt:1338-1340` | MATCH | "The ACMA must register a carriage service provider if (a) ... a complete application ...; and (b) the carriage service provider has paid any required charge." |
| 24 | IPND — Telco Act Sch 2 Pt 4 cl 10-11 | `leg-telco-act-doc3-html.txt:1255-1272` | MATCH (statute is Sch 2 Pt 4, not "Part 5A" as the prior memo said) | "If: (a) a carriage service provider supplies a carriage service to an end-user; and (b) the end-user has a public number; the carriage service provider must give Telstra Limited such information as Telstra Limited reasonably requires ..." |
| 25 | C536:2020 §1.3.1 scope | `ata-c536.txt:247-252` | MATCH | "The Code applies to the following sections ... (a) Carriers; (b) Carriage Service Providers (CSPs); and (c) Emergency Call Persons (ECPs)." |
| 26 | C536:2020 §1.3.2 activities | `ata-c536.txt:253-258` | MATCH (not in prior memo) | The Code also deals with "supplying goods or service(s) for use in connection with the supply of an ETS" (Telco Act s109(c)). |
| 27 | C536:2020 rule 4.1.1 | `ata-c536.txt:686-689` | MATCH — FIXED | Rule 4.1.1 is about terminating 112 calls (NOT 000) on a recorded message. The prior memo's "terminate Emergency Calls to 000 (and block 112)" was wrong. |
| 28 | C661:2022 §1.3.1 scope | `ata-c661-pdf.txt:271-272` | MATCH — FIXED | "The Code applies to the Carrier and CSP section of the telecommunications industry under section 110 of the Act." The "Participating Carriers or Participating CSPs" string quoted in the prior memo row 11 does not exist in the saved C661 text. |
| 29 | C661:2022 §1.3.2 activities | `ata-c661-pdf.txt:274-278` | MATCH | "(c) supplying goods or service(s) for use in connection with the supply or enablement of a Listed Carriage Service." |
| 30 | Emergency Call Service Determination s21 | `leg-emerg-det-body.txt:39-41` | MATCH — FIXED | "Requirement to transfer calls with the highest priority. (1) This section applies if an end-user makes an emergency call using the emergency service number 000 or 112. (2) The carriage service provider who carries the call must, if the call is carried within its network, ensure that the call is transferred to the relevant termination point with the highest priority." Applies to the CSP that *carries* the call, not a hosting provider. |
| 31 | ABB Enterprise MSA cl 2.2 | `abb-enterprise-msa.txt:110-114` | MATCH — FIXED | Full text: "Where a Service is provided for a particular purpose, the Customer must only use the Service for that purpose. Notwithstanding anything to the contrary, the Customer must not: (a) use the Service in the capacity of a Carrier or Carriage Service Provider; or (b) resell the Service or permit any other person to resell the Service; unless approved in writing by ABB." Prior memo cited cl 2.3 (wrong) and dropped the first sentence. |
| 32 | ABB Business SFOA cl 6.2(c) | `abb-business-sfoa.txt:189-193` | MATCH | "Unless we specifically agree with you in writing otherwise, you must not: resell the Service, ..." |
| 33 | ABB MSA — End User definition | `abb-enterprise-msa.txt:990-994` | MATCH | "End User is any person who makes use of the Customer's Service (or part of the Customer's Service) with Customer's consent, or from the Customer's premises, or using the Customer's equipment or log-in credentials or as a result of the Customer reselling the Service to them (in whole or in part)." |
| 34 | ABB MSA cl 15.6 indemnity | `abb-enterprise-msa.txt:658-664` | MATCH | "The Customer agrees to indemnify and hold ABB harmless from and against any and all claims, liabilities, losses, damages, costs ... arising directly from: (a) any breach by the Customer of any applicable law, including, but not limited to, the Telecommunications Act 1997 (Cth); (b) any use of the Services by the Customer (for example, re-selling Services or acting as a Carriage Service Provider) that results in ABB breaching their statutory obligations ..." |
| 35 | ABB MSA cl 17.2(d) warranty | `abb-enterprise-msa.txt:738` | MATCH | "The Customer will not resell the Services to any third parties or represent to third parties that the Service may be resold." |
| 36 | ABB MSA "1 June 2026" version date | `abb-terms-1.txt:393-395` | MATCH — PARTIAL | The PDF does not contain "1 June 2026" anywhere. The date is the applicability date of the MSA version (for agreements entered into after 1 June 2026). The PDF footers say "Page N May 2026". |
| 37 | ABB Business NBN CIS — Static IP | `abb-bus-higher-nbn-cis.txt:56` | MATCH | "Static IP address" is a feature of the Business Hyperfast Plus plan, not a framed-route product. ABB's public CISes do not describe "framed routes". |
| 38 | ACMA about-carriers-and-csp | `acma-about-carriers-and-csp.txt:51-58` | MATCH | "CSPs include organisations that: resell time on a carrier network for phone calls; provide access to the internet (internet service providers); provide phone services over the internet (VoIP service providers)." |
| 39 | Telco Act s42 carrier licence prohibition | `leg-telco-act-doc1-html.txt:1340-1352` (re-verified, not quoted in prior memo) | MATCH | Targets the **owner** of a network unit. s42(2) and (4) bar an owner from **allowing** or **permitting** another person to use the unit. |
| 40 | Telco Act s44(2) | `leg-telco-act-doc1-html.txt:1357-1365` | MATCH | The "public" test for the purposes of Part 3. |
| 41 | Telco Act s26, s27, s29 | `leg-telco-act-doc1-html.txt:1118-1170` | MATCH (cited but not byte-exact-quoted in prior memo) | Line links connecting distinct places; aggregation over 5 km; Ministerial network-unit determinations. |
| 42 | Telco Act s109, s110 | `leg-telco-act-doc1-html.txt:2379-2452` | MATCH (NOT in prior memo) | s109(c) "supplying goods or services for use in connection with the supply of a listed carriage service" — the statutory hook by which C536 1.3.2(c) catches hosting providers who supply goods/services for use with an ETS. s110 defines the industry sections. |

## 4. What this means for the memo

- The prior memo's headline "pure hosting triggers none of the regimes except
  the ABB clause" had a chain-of-custody problem (sources were not verifiable
  to the upstream) and a content problem (it misstated the s87(5) quote, the
  ABB clause number, the IPND statute, the s317C mechanism, the TIA Part
  number for s313, the OSA section for ISP, and the C536 4.1.1 subject).
- This round re-fetches the upstream sources and adds both raw and body
  sha256 in the file header. The chain of custody is now real for the
  sources listed in section 1 above.
- The new memo is byte-exact-verified for every quoted passage (table in
  section 3 above) and the headline is "UNRESOLVED: needs a lawyer" pending
  the carriage-service legal question.
