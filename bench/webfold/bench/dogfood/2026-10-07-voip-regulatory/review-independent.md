# Independent adversarial review (Claude Sonnet 5.5, fresh context; NOT Codex: quota exhausted until 2026-10-10)

Research review of `memo.md`, not legal advice. Method: only the saved files under `sources/`, read with grep/sed
(no network). Line numbers are file lines in the saved text (HTML entities such as `&#xa0;` ignored). Paths are
relative to `bench/docs/architecture/voip-customer/regulatory/`. I did not edit memo.md or any other file.

Short version: the memo's quotes are mostly real, but the headline verdict skips the one question that decides
it. Memo line 16 says Tasmanian "sells VMs, IP transit, and managed network services". IP transit and routed
public IP space is a "service for carrying communications" (Telco Act s7, `leg-telco-act-doc1-html.txt:647`). The
memo quotes that definition in 2.1 and never applies it to Tasmanian's own supply.

---

## 1. PASSAGE CHECK (the 14 passages listed in memo section 7)

| # | Passage and memo cite | Result | Notes |
|---|---|---|---|
| 1 | Telco Act s7 `carrier` @ leg-telco-act-doc1-html.txt:650 | MATCH | "carrier means the holder of a carrier licence." Supports only the definition. |
| 2 | s7 `carriage service` @ :647 | MATCH | "a service for carrying communications by means of guided and/or unguided electromagnetic energy." Quoted but never applied (see 2a). |
| 3 | s87(1) @ :2069 | MATCH | Line 2069 is the heading; the text is at 2071-2075. The quote is verbatim. The memo misses what it says: the test is *supplying* a listed carriage service to the public *using a carrier-owned network unit*. Owning no network unit is irrelevant to CSP status. ACMA's own page (`acma-about-carriers-and-csp.txt`) says a CSP "does not have its own network units". |
| 4 | s87(5) intermediary @ :2113 | MISMATCH (not byte-exact, wrong line) | Line 2113 is s87(8). Subsection (5) is at :2101-2107. Actual text: "(a) a person (the first person), for reward, arranges, or proposes to arrange, for the supply of a listed carriage service by a carriage service provider to a third person; and (b) the first person would be a carriage service provider under subsection (1) or (2) if the person had supplied that carriage service; and (c) the commercial relationship ... is governed ... by an agreement ... that deals with one or more matters relating to the continuing supply of the service ...; and (d) the conditions (if any) specified in a determination under subsection (8) are satisfied". The memo's block-quoted version is a compressed paraphrase that drops (c) and (d). Memo 2.3 also says "at line 2130 onwards", which is s89. |
| 5 | TIA s5 `carrier` @ leg-tia-act-doc1-html.txt:523 | MATCH | "(a) except in Parts 5-4 and 5-4A: (i) a carrier ...; or (ii) a carriage service provider". |
| 6 | TIA s187A(3) @ leg-tia-act-doc2-html.txt:378 | MATCH | Verbatim, including the missing close-paren in the source. 187A(3) is at :378 and (3) itself is at :388. Supports the memo, but the (b)(ii) "internet service provider (within the OSA)" limb is the hinge for Tasmanian (see 2d). |
| 7 | Telco Act s313(1) @ leg-telco-act-doc2-html.txt:753 | MATCH | Verbatim. The memo omits s313(2) and (4), which put duties on a "carriage service intermediary" (:758, :771). |
| 8 | s317C items 3 and 7 @ :1003 | MATCH | Item 3 and item 7 wording is exact. The surrounding claims are wrong (see 2g): items 4 and 5 (electronic service, and a service ancillary to one) are not mentioned. |
| 9 | SOCI s5 `critical telecommunications asset` @ leg-soci-act-html.txt:566 | MATCH | Verbatim with ellipses. The memo's "s5(1)" is cosmetic (no subsections). |
| 10 | SOCI s12F(1) @ :1400 | MATCH | Verbatim with ellipses. The memo's row 9 ignores s12F(2) (:1414-1421) and the s5 definition of `business critical data` (:444) (see 2h). |
| 11 | Numbering Plan 2025 s113 @ leg-numplan-2025-asmade.txt:1333 | MATCH | "A carriage service provider **may** apply to the ACMA to be registered." The memo 2.2 says the Plan "requires" a CSP to apply and memo section 3 item 1 treats registration as a mandatory customer credential. The text is permissive. |
| 12 | s114 @ :1339 | MATCH | Verbatim. |
| 13 | ABB Enterprise MSA "clause 2.3" @ abb-enterprise-msa.txt | MATCH on text, MISMATCH on clause number | The clause is **2.2** (:110-114), not 2.3. The text is verbatim, but the memo drops the first sentence of 2.2: "Where a Service is provided for a particular purpose, the Customer must only use the Service for that purpose." 2.3 is the End User clause (:116). |
| 14 | ABB Business SFOA 6.2(c) @ abb-business-sfoa.txt | MATCH | :189-193, verbatim. The "pre 1 September 2026" label is supported by `abb-terms-1.txt:425`. |

Other quoted or cited items that fail (not in the 14, but quoted in section 2):
- 2.7 puts in quote marks "s317E text: 'If the eSafety Commissioner, the Director-General of ... ASIO ... gives a
  technical assistance request to a designated communications provider'". s317E is "Listed acts or things". The
  string "eSafety" first appears in the Act at `leg-telco-act-doc2-html.txt:9123`, far outside Part 15
  (:859-2723). The quote is not in the sources.
- Row 11 puts "Participating Carriers or Participating CSPs" in quote marks as C661 wording.
  `grep -i participating ata-c661-pdf.txt` finds nothing. C661 s1.3.1 actually says: "The Code applies to the
  Carrier and CSP section of the telecommunications industry under section 110" (:271-272).
- 2.4 says "Section 21 of the Determination and C536 rule 4.1.1 require carriers and CSPs providing a Fixed Local
  Service to terminate Emergency Calls to 000 (and block 112)". C536 4.1.1 (:686-689) only covers terminating
  calls to **112** on a recorded message. The Determination s21 title in the saved TOC is "Requirement to transfer
  calls with the highest priority" (`leg-emerg-other.txt:111`), and the body is not saved.
- 2.9 cites the `data storage or processing service` definition at "lines 620-635". It is at :593-602 and has a
  limb (c) "a service that is specified in the rules" that the memo drops.
- The ACMA quote "certain VoIP and satellite services" is real (`acma-emergency-calls.txt:79`). The memo's gloss,
  that it "acknowledges that some VoIP services do not deliver 000 and that the obligation sits on the operator
  of the ETS", is not in the page.

---

## 2. VERDICT CHECK

### 2a. Rows #1-#3: is Tasmanian's own supply of routed IP and transit a "carriage service"?

The memo does not address this, and its own text concedes the facts.

- Memo line 16 and line 99: "sells VMs, IP transit, and managed network services" and "supplies virtual machines
  and IP transit". Brief: it also supplies "routed public IP space from ABB framed routes".
- s7 `carriage service` = "a service for carrying communications by means of guided and/or unguided
  electromagnetic energy" (:647). Carrying IP traffic between a customer's VMs/IP block and the internet falls
  within that wording. The memo asserts "Tasmanian does not supply a listed carriage service" without applying it.
- s7 `internet carriage service` = "a carriage service that enables end-users to access the internet"
  (`leg-telco-act-doc1-html.txt:770`; SOCI act :712 has the same). The memo never uses this definition.
- s16(1)(a) (:957-962): a "listed carriage service" is any carriage service between points in Australia (or
  Australia and abroad). The memo's s16 gloss, "public telecommunications service", "public emergency service",
  is not what s16 says. s16 contains no such labels, and the memo's Terminology block (memo lines 24-26)
  mis-states it too.
- s88(2) (:2116-2119): supply is "to the public" where the service carries communications between 2 end-users
  each outside the supplier's immediate circle. s23 (:1035) limits the "immediate circle" to employees, officers
  and related bodies corporate. A separate VoIP company and its subscribers/callers are all outside Tasmanian's
  circle.
- ACMA (`acma-about-carriers-and-csp.txt`, updated 24 March 2026): CSPs "include organisations that ... provide
  access to the internet (internet service providers) ... provide phone services over the internet (VoIP service
  providers)". The memo does not cite this ISP statement, which cuts against its verdict.
- Result: the s87(1) elements (supplies; listed carriage service; to the public; over a carrier-owned network
  unit, here ABB's) are plausibly met by the transit/routed-IP supply alone, with no SBC and no numbers. The memo's
  flip facts (running an SBC, holding numbers) are not the legal trigger. The legal trigger is supplying the
  carriage service. A lawyer may still conclude a data-centre "IP transit" resale is not caught, but the memo gives
  no source-based reason either way. Rows #2 and #3 are UNSUPPORTED.
- Row #3 uses the wrong frame. Memo 2.3 asks whether Tasmanian arranges for the customer's *end-users* to
  receive voice. s87(5)(a) is about arranging "the supply of a listed carriage service by a carriage service
  provider [ABB] to a third person [the customer]". Passing ABB framed routes to the customer under a continuing
  agreement for reward fits (a)-(c) on its face. Only (d) (a ministerial determination under s87(8), not
  saved) could take it out. s313(2) and (4) apply to such a person.

### 2b. Row #1 (carrier licence, s42/s56)

- s42 (:1340-1352) is aimed at the **owner** of a network unit, not "a person". s42(2) and (4) also bar an owner
  from allowing or permitting **another person** to use the unit to supply a carriage service to the public. The
  memo's 2.1 paraphrase drops "owner" and never mentions s42(2)/(4). s44(2) (:1357-1365) supplies the "public"
  test.
- A network unit is a line link joining distinct places at least 500 m apart (s26, :1125-1131). Multiple owned
  line links aggregate over 5 km (s27, :1133-1146); the aggregation also works across related companies (s27(2)).
  A facility specified in a Ministerial determination also counts (s29, :1170). The memo cites s26 only and
  asserts as fact that Tasmanian "does not own or operate cables between distinct places in Australia". Nothing in
  the saved sources establishes that, and a hosting provider with its own inter-site fibre, or a cross-connect
  between separate properties, is the normal case. s36-s40 say when places count as one area.
- Conclusion: the legal reading is right (no network unit, no licence) but only on a stated fact assumption.
  CONFIRMED-WITH-CAVEAT. The flip fact should also say "owning or leasing as owner a line link over 500 m
  between distinct properties, or allowing a customer to use one to supply the public".

### 2c. Row #4 (000 / Emergency Call Service Determination, C536)

- C536 s1.3.1 is quoted correctly (`ata-c536.txt:247-252`). But s1.3.2 (:253-258) also says the Code deals with
  "supplying goods or service(s) for use in connection with the supply of an ETS", and s1.3.3 says it applies to
  Carriers, CSPs and ECPs. The memo never considers whether hosting the PBX that is the ETS is such an activity.
  Telco Act s109(c) (:2379-2390) is the statutory source: "supplying goods or services for use in connection with
  the supply of a listed carriage service". s109(f) also lists "installing, maintaining, operating or providing
  access to ... a facility used to supply a listed carriage service". Part 6 obligations attach to industry
  sections in s110, so whether a hosting provider is in a section depends on the ACMA s110(3) determinations,
  which are not saved.
- The Determination itself (`leg-emerg-other.txt`, F2019L01509) is a TOC only (22 KB, 277 lines; the memo
  admits this in section 6). Row 4 is therefore tested against C536 only. The TCPSS Act text is not saved
  (`leg-C2004A00441.txt` is a 5 KB series page).
- `leg-emerg-det-2019.txt` is the *Trial Network Units* exemption (F2019L00317), not the emergency determination
  (dogfood-webfold.md:71 admits this). `leg-emerg-other2.txt` is F2024L01447 (customer communications for outages,
  per the dogfood log).
- CONFIRMED-WITH-CAVEAT: plausibly right on the customer bearing the ETS duty, but derivative of #2, and the
  rule-level cites above are wrong.

### 2d. Row #5 (data retention) and the OSA gap

- s187A(3)(b): the service must be "operated by a carrier" or "an internet service provider (within the meaning of
  the Online Safety Act 2021)". s5 `carrier` for Part 5-1A includes a CSP (:523). If #2 is wrong, #5 flips.
- The memo says Tasmanian is not an ISP "(OSA s5 ... does not supply an internet carriage service to the
  public)". That is not verified (memo section 6 admits the OSA body was not extracted). The OSA ISP definition
  is in **s19** and "supply of internet carriage service to the public" is **s20** (`leg-online-safety-text.txt:99-101`).
  The cite to "s5" is wrong, and no OSA body text is saved at all. All six `leg-online-safety-*.txt` files are
  TOC only. Routed IP for the customer's VMs plausibly "enables end-users to access the internet" (see 2a).
- s187A(4)(c) (:407-410, "operated by another person" at :410) shows the Act's "over the top" carve-out applies to the content of a service that uses
  another provider's service. That helps the customer, and it is a further reason an ISP-layer provider (ABB, and
  possibly Tasmanian) is the retention entity.
- UNSUPPORTED on the source set (the dispositive definition is not saved), and rests on #2.

### 2e. Row #6 (s313)

- The memo's reading (s313 attaches to a carrier/CSP "operation of networks or supply of carriage services") is
  textually right. It omits s313(2) and (4) (carriage service intermediaries have the duties).
- Memo section 5 calls this "TIA s313/Part 13" and "interception ... Telco Act Part 13". s313 is in Telco Act
  Part 14 (`leg-telco-act-doc2-html.txt:731`). Part 13 is "Protection of communications". There is no TIA
  "Part 13" and no TIA "s313".
- Section 5's call-recording claim is wrong in a way that matters for the hosting provider: TIA s7(1) (:1882-1886)
  says "A person shall not: (a) intercept; (b) authorize, suffer or permit another person to intercept; or (c) do
  any act or thing that will enable him or her or another person to intercept" a passing communication. It binds
  "a person", not just carriers and CSPs. It is relevant to a host with admin or port-mirror access to the PBX
  VMs. The memo never cites s7.
- CONFIRMED-WITH-CAVEAT, derivative of #2.

### 2f. Rows #7 (TSSR / Part 15)

- Row 7's own label is wrong. "Telecommunications Sector Security Reforms (TSSR)" and "Telco Act Part 15 (s313 +
  s317A-s317ZT)" mix three things: s313 is Part 14 (national interest), industry assistance is Part 15, and the
  security reforms are SOCI Part 2D (`leg-soci-act-html.txt:181`) plus Part 14.
- The mechanism in memo 2.7 is wrong. s317C (:1003) is a **definitional table**. A person who matches an item
  **is** a designated communications provider with no ministerial or agency "designation". The notices are then
  served on such a person. The memo's "Part 15 regime requires a *designation*" rests on the invented s317E
  quote.
- Items 4 and 5 are the dangerous ones: item 4 "provides an electronic service that has one or more end-users in
  Australia"; item 5 "provides a service that facilitates, or is ancillary or incidental to, the provision of an
  electronic service that has one or more end-users in Australia". s317D(1)-(2) defines "electronic service" to
  include "a website". A hosting provider fits item 5 and item 7 ("supplies ... operates a facility") today. The
  memo says "DOES NOT APPLY".
- The "flip fact" names "TIO". The Telecommunications Industry Ombudsman is not an interception agency. Do not rely
  on the flip fact as written.
- Verdict: the memo's own text ("could be designated") conflicts with its table ("DOES NOT APPLY"). WRONG as
  stated. The defensible statement is "no standing obligation, but Tasmanian is plausibly already a DCP and can be
  served TARs/TANs/TCNs".

### 2g. Row #8 (SOCI critical telecommunications asset)

- Quote and structure match. The test turns entirely on "owned or operated by a carrier or a carriage service
  provider" (:566-572), so it is derivative of #2: if Tasmanian is a CSP (ISP supply), its network is a critical
  telecommunications asset. Also, Part 2D "enhanced security regulation for critical telecommunications assets"
  (:181) exists in the saved Act and is not analysed.
- SOCI is more relevant to ABB than to Tasmanian. A small business that is ABB's "End User" is not itself caught.
- CONFIRMED-WITH-CAVEAT.

### 2h. Row #9 (SOCI s12F)

- The memo is internally inconsistent. Memo 2.8 says the VoIP customer will be a CSP whose voice network is a
  critical telecommunications asset, and s12L(1)(a)(ii) (:1537-1541) makes the CSP its responsible entity. Row 9's
  flip fact then treats the customer being a responsible entity as exceptional ("e.g., a critical banking,
  hospital, water..."). On the memo's own premise, s12F(2) applies on the customer side.
- "Business critical data" (:444-450) includes (a) personal information relating to at least 20,000 individuals,
  and (c) "information relating to any systems needed to operate a critical infrastructure asset". CDRs,
  subscriber data and PBX/SIP configuration on Tasmanian's VMs can fit. The remaining question is whether the
  asset is used "wholly or primarily" for that data storage/processing service, and whether the "rules" carve it
  out. The Rules are not saved.
- The memo also leaves out the live knowledge test and the s12F(3) duty on the customer to tell Tasmanian
  (:1423-1431). It lists that duty in section 3 item 15 but does not feed it back into row 9.
- CONFIRMED-WITH-CAVEAT, weaker than "high".

### 2i. Row #10 (Numbering Plan)

- s113/s114 are real. s113 is "may apply", so "must be a registered CSP to be allocated numbers" is not shown by
  these sections (the allocation rules in Part 2 are not quoted). The conclusion for Tasmanian holds, but it is
  derivative of #2. CONFIRMED-WITH-CAVEAT. The `asmade` text is the as-made 24 March 2025 version, not a current
  compilation (the `-html` copy is TOC only).

### 2j. Row #11 (C661)

- Scope text is C661 s1.3.1 (the "Carrier and CSP section"). The quoted "Participating" wording does not exist.
  s1.3.2(c) lists "supplying goods or service(s) for use in connection with the supply or enablement of a Listed
  Carriage Service" as an activity the code addresses, but 1.3.1 limits who it binds. s1.3.6 excludes scam calls
  delivered independently of a carrier's/CSP's voice switches. CONFIRMED-WITH-CAVEAT.

### 2k. Row #12 (IPND)

- Trigger statute is wrong. The saved Act has no "Part 5A"
  (`grep 'Part 5A' sources/*.txt` -> nothing). The IPND duty is Schedule 2 Part 4, clauses 10-11
  (`leg-telco-act-doc3-html.txt:1255-1272`): a CSP that supplies a carriage service to an end-user with a
  public number must give IPND information. Tasmanian is outside that only if it is not a CSP supplying a
  numbered service. The cited `acma-ipnd.txt` is about access to the IPND by directory publishers and researchers,
  not about upload duties. "C555:2024" appears only in `ata-codes.txt` and `ata-c536.txt`, as a title.
- CONFIRMED-WITH-CAVEAT (right outcome for a non-numbering host; wrong statute, wrong source).

### 2l. Row #13 (ABB clause) - see section 3.

---

## 3. ABB CLAUSE

- `sources/abb-enterprise-msa.txt:110-114`, clause **2.2** (not 2.3): "Where a Service is provided for a particular
  purpose, the Customer must only use the Service for that purpose. Notwithstanding anything to the contrary, the
  Customer must not: (a) use the Service in the capacity of a Carrier or Carriage Service Provider; or (b) resell
  the Service or permit any other person to resell the Service; unless approved in writing by ABB." The memo's
  quote omits the first sentence and miscites the number.
- "1 June 2026": no "1 June" text in the MSA PDF. Every footer says "Page N May 2026"
  (e.g. :12, :74). The date is supported only indirectly: `abb-terms-1.txt:395` lists "Enterprise and Government
  MSA - MSA Entered into after 1 June 2026" pointing to this PDF, and :399 lists the earlier MSA for agreements
  "between 13 May 2024 and 1 June 2026". So 1 June 2026 is the applicability date of this version, not the
  document's date. Supported as "version for agreements entered after 1 June 2026", not as "dated 1 June 2026".
- The memo's reading ("clause (a) satisfied if Tasmanian doesn't bill for voice; the customer signs its own
  MSA with ABB and is not in Tasmanian's contract chain at all") contradicts the brief, under which Tasmanian
  supplies the customer routed public IP space from ABB framed routes. If Tasmanian passes ABB-delivered routed
  space to its customer, clause 2.2(b) ("resell the Service or permit any other person to resell the Service") is
  the live limb, and 2.2(a) is live if Tasmanian is itself a CSP (section 2a). Related terms the memo does not
  mention: 17.2(c)-(d) (warranties: no resale, no representation that the Service may be resold; :738), 15.6
  indemnity for "re-selling Services or acting as a Carriage Service Provider" that exposes ABB to ACMA action
  (:655-664), 2.1(e) (customer must hold all authorisations and licences, :108), 2.3 and the End User definition
  (:116, :990-994: anyone using the Customer's equipment).
- The saved sources do not show that the Enterprise MSA covers "framed routes" (grep: no "framed" in any ABB
  file). `abb-bus-higher-nbn-cis.txt` lists only "Static IP address". So the memo cannot say which contract
  governs a framed-route product.
- Row 13 also calls ABB's clause "the one real legal exposure". That is too narrow. The ABB clause is evidence that
  ABB itself regards carrier/CSP use as a regulated status. CONFIRMED-WITH-CAVEAT.

---

## 4. MISSING REGIMES

| Regime | Saved source coverage | Did the memo miss it? |
|---|---|---|
| Whether Tasmanian's IP transit/routed IP is a carriage service / internet carriage service (Telco Act s7, s16, s87, s88; ACMA "ISPs are CSPs") | `leg-telco-act-doc1-html.txt:647,770,957,2069,2114`; `acma-about-carriers-and-csp.txt` | Yes: the dispositive question is not analysed. |
| Online Safety Act: "hosting service" (s17), "hosting service provider" removal notices (ss66, 79, 90, 110), ISP (s19), supply of internet carriage service (s20), industry codes/standards | `leg-online-safety-text.txt` is TOC only (:95-99, :275, :307, :331, :387, :703) | Yes. A hosting provider is a named OSA category; the memo only touches the ISP definition and mis-cites it as s5. |
| Telco Act s109(c),(f) "telecommunications activity" and s110 industry sections; C536 s1.3.2(c); C661 s1.3.2(c) | `leg-telco-act-doc1-html.txt:2379-2390,2437-2452`; `ata-c536.txt:253-258`; `ata-c661-pdf.txt:274-278` | Yes. Never considered whether hosting the voice platform is a regulated activity. |
| s313(2),(4) carriage service intermediary duties | `leg-telco-act-doc2-html.txt:758,771` | Yes (only s313(1),(3) quoted). |
| s317C items 4-5 (electronic service / ancillary), s317D (website) | `leg-telco-act-doc2-html.txt:1003-1100` | Yes. Tasmanian is plausibly already a DCP. |
| TIA s7 (prohibition on interception applies to any "person"); TIA Part 5-4 interception capability plans; nominated CSP | `leg-tia-act-doc1-html.txt:1882`; `leg-tia-act-doc2-html.txt:791` | Yes for s7. Memo section 5 says recording/interception only binds carriers and CSPs. |
| Carrier-licence exemptions (ss45-51) and s29 Ministerial network units; nominated carrier declaration (s81) | `acma-apply-carrier-licence.txt:23-31,121-135`; `leg-telco-act-doc1-html.txt:1170,1387-1508` | Partly: exemptions and s27/s29 not mentioned. |
| SOCI Part 2D (critical telecommunications assets), s12F(2), s12L | `leg-soci-act-html.txt:181,1414,1535` | Partly (Part 2D named, not analysed). |
| Privacy Act APP 1-13 / notifiable data breaches for call recordings and CDRs; Australian Consumer Law; Spam Act 2003; DNCR Act | No Act text saved. `acma-scams-spam-telemark.txt` is a general ACMA page only. | Listed only as customer duties in section 3 with no sources. Not analysed for Tasmanian as a processor/host. |
| TCPSS Act 1999 (CSG, Emergency Call Service Determination duties, ECP regime), TCP Code C628, number portability codes C540/C570 | TCPSS only as a 5 KB series page; codes appear only as titles in `ata-codes.txt` | Cited in rows 4/section 3/5 without body text. |
| Telco Act Part 13 (protection of communications; disclosure/use duties) | `leg-telco-act-doc1-html.txt:4692` | Mislabelled in memo section 5 as "interception". |
| Radiocommunications Act | Saved (`leg-c2004a04465.txt`) | Not relevant; no issue. |

Nothing saved contradicts rows 1-13 on its face. The ACMA ISP statement, s7 `internet carriage service`, s88(2),
s109(c)/(f), s317C items 4-5 and C536 s1.3.2(c) are the saved items that cut against the verdicts.

---

## 5. INTEGRITY

"90 of 90 sha256 OK" only shows that each file's header hash equals the hash of the cleaned body text between the
BEGIN BODY/END BODY markers (I reproduced this independently: 90 of 90 files match, `_search-acma-baseline.txt`
has no markers). The hashes were re-derived from the body in f5604da, so the check is self-referential and does
not show that the text matches the upstream web page or PDF (the header's "Exit bytes" are for the raw fetch, e.g.
1,551,887 bytes for doc1) or that the body is complete.

Truncated or TOC-only sources and what rests on them:

| Source | State | Verdicts affected |
|---|---|---|
| `leg-emerg-other.txt` (Emergency Call Service Determination 2019, F2019L01509), `leg-emergency-det-search.txt` | TOC only | #4 (s21 characterisation is unsupported) |
| `leg-emerg-det-2019.txt` | Wrong instrument (Trial Network Units, F2019L00317) | #4 (nothing usable) |
| `leg-online-safety-text/-latest/-doc1/-doc2/-old/-asmade/-series.txt` | TOC only | #5 (ISP definition not available) and the missing hosting-service regime |
| `leg-C2004A00441.txt` (TCPSS Act) | 5 KB series page | #4 (TCPSS duties) |
| `leg-telco-act-latest.txt`, `legislation-telco-act-1997*.txt`, `leg-tia-act-latest.txt`, `legislation-tia-*.txt`, `leg-soci-act-latest.txt`, `legislation-soci-*.txt`, `leg-numplan-2025-html.txt` | TOC or search pages (dogfood-webfold.md:60-68). Body text exists only in the `-doc1/2/3-html`, `leg-soci-act-html`, `leg-tia-act-doc1/2-html` and `leg-numplan-2025-asmade` copies | OK where the body copy was used |
| `leg-numplan-2025-asmade.txt` | As-made 2025-03-24 text, not a current compilation | #10 (later amendments unchecked) |
| `leg-telco-act-doc*-html.txt` | Compilation 117 dated 4 June 2026, four months before the 7 October fetch | All Telco Act rows (any later amendment unchecked) |
| `leg-online-safety-text.txt` URL | Fetched from a `2026-12-11` future-dated URL; the TOC links point at the 2026-09-12 version | #5 |
| `acma-ipnd.txt` | Real page, but about IPND access, not CSP upload duties | #12 |

No full-text source is clearly cut off mid-document (checked doc1/doc2/doc3, tia doc1/doc2, soci-html, numplan asmade,
C536, C661, ABB MSA and SFOA, which all end at an END BODY marker after the last section/page).

---

## 6. VERDICT

| # | Regime | Rating | Main reason |
|---|---|---|---|
| 1 | Carrier licence | CONFIRMED-WITH-CAVEAT | Right law, but omits "owner", s42(2)/(4), s27 aggregation, s29; rests on an unverified "no cables" fact |
| 2 | CSP (s87) | UNSUPPORTED | Never applies s7 `carriage service` / `internet carriage service` or s88(2) to Tasmanian's own IP transit and routed-IP supply; ACMA says ISPs are CSPs |
| 3 | Intermediary (s87(5)) | UNSUPPORTED | Quote not verbatim; wrong frame (should ask whether it arranges ABB's carriage service to the customer); (d) determination unchecked |
| 4 | 000 / C536 / Determination | CONFIRMED-WITH-CAVEAT | Determination body not saved; s21 and C536 4.1.1 misdescribed; C536 s1.3.2(c) and Telco Act s109(c) not considered |
| 5 | Data retention | UNSUPPORTED | Depends on the OSA ISP definition (TOC only, mis-cited as s5) and on #2 |
| 6 | s313 / interception | CONFIRMED-WITH-CAVEAT | Derivative of #2; omits s313(2),(4) and TIA s7; Part 13/14 mislabelled |
| 7 | TSSR / Part 15 | WRONG | Fabricated s317E quote; no "designation" step; items 4-5 and 7 make a hosting provider a DCP now; "TIO" error; TSSR mislabel |
| 8 | SOCI critical telecom asset | CONFIRMED-WITH-CAVEAT | Right quote; derivative of #2; Part 2D not analysed |
| 9 | SOCI s12F | CONFIRMED-WITH-CAVEAT | Inconsistent with memo 2.8; s12F(2) and "business critical data" (20,000 individuals; systems needed to operate an asset) could apply |
| 10 | Numbering Plan | CONFIRMED-WITH-CAVEAT | s113 is "may", memo says "requires"; derivative of #2 |
| 11 | C661 | CONFIRMED-WITH-CAVEAT | "Participating" quote does not exist; actual scope is the Carrier/CSP section |
| 12 | IPND | CONFIRMED-WITH-CAVEAT | Statute is Sch 2 Pt 4 cl 10-11, not "Part 5A"; cited ACMA page is wrong |
| 13 | ABB MSA | CONFIRMED-WITH-CAVEAT | Clause is 2.2 not 2.3; memo ignores 2.2(b) on passing framed routes on; contradicts brief by saying customer has its own MSA |

Overall confidence in "pure hosting triggers none of the regimes except the ABB contract clause": **LOW**. If
"pure hosting" really means VMs only, with the customer buying its own ABB service and IP space, the narrow claim
is plausible. As written, with Tasmanian supplying routed public IP space and IP transit over ABB framed routes,
the saved sources point the other way on the carriage-service question, and the memo does not address it.

Single most dangerous gap: the memo never asks whether Tasmanian's own supply of IP transit and routed public IP
space is a "carriage service" supplied "to the public" over a carrier-owned network (ABB). If it is, Tasmanian is a
CSP (and a carriage-service intermediary for ABB's framed routes) with no SBC or numbers involved. That would cascade
into rows 3-6, 8, 10-12 and into ABB clause 2.2(a), and it would be a breach of that clause rather than merely an
approval point.

## Three most important corrections to the memo

1. Add the missing analysis of whether supplying IP transit and routed public IP space is a "carriage service"
   (s7, s16, s88(2), s87(1)/(5); ACMA's "ISPs are CSPs"; "internet carriage service" at :770). Until that is done,
   downgrade rows 2, 3, 5 to "unresolved" and every row that says "Tasmanian is not a CSP" to conditional. Fix the
   s16 gloss and the s87(5) quote and line numbers (:2101, not :2113).
2. Rewrite row 7 and 2.7: s317C is a definitional table, so no "designation" is needed; items 4, 5 and 7 plausibly
   already cover a hosting provider. Remove the "s317E" quote (not in the sources) and the "TIO" flip fact.
3. Fix the ABB analysis: clause 2.2 (not 2.3, with the "particular purpose" first sentence), apply 2.2(b) to
   passing ABB-delivered framed routes to the customer, drop the "customer signs its own MSA" assumption (or state
   it as a changed fact), and note 15.6/17.2(d). Also correct the wrong statute and source cites (IPND is
   Sch 2 Pt 4, not "Part 5A"; the C661 "Participating" quote; the "TIA s313/Part 13" label; the OSA ISP
   definition is s19, with the hosting-service regime at s17).
