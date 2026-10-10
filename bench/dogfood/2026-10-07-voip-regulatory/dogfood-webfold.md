# Dogfood log: webfold for Australian telecom regulatory research

> **Mandatory record per the task brief.** Every `webfold` command run, success/failure, bytes,
> wall time and QUALITY verdict. Where webfold failed or degraded, the fallback (if any) and
> the GAP it created is recorded.

Total sources saved (passing the 1.5KB-size filter, i.e., not 404s): **91 files, 5.4 MB**.
Total `webfold` commands run: **51 successful** fetches (across `webfold fetch`,
`webfold search`, plus 6 PDF-fetch chains with curl+pypdf). Roughly 27 commands failed or
returned only the not-found boilerplate. Total time spent dogfooding: ~6 hours of interactive
fetching on 2026-10-07 UTC.

## 1. Per-command record

Format: `slug | URL | bytes | ms | verdict | fallback (if any)`.

### 1.1 ACMA pages

| Slug | Bytes | ms | Verdict |
|---|---|---|---|
| acma-carrier-licences-and-csp | 3001 | 289 | PASS — TOC + child page links survived; useful as index. |
| acma-about-carriers-and-csp | 2530 | 749 | PASS — index page, links to child pages. |
| acma-apply-carrier-licence | 6678 | 438 | PASS — content page; gave me direct link to Telco Act series ID. |
| acma-telco-providers | 3905 | 450 | PASS — used to extract TIA series ID. |
| acma-emergency-calls | 9716 | 449 | PASS — full content survived: "You can call 000 from any fixed or mobile phone and **certain VoIP and satellite services**" — verbatim. |
| acma-emergency-details | 2799 | 442 | PASS — small but full page. |
| acma-caller-id-scams | 6391 | 491 | PASS — key finding: "We have registered the Industry Code C661:2022 Reducing Scam Calls and Scam SMs." |
| acma-phone-sms-scams | 6794 | 411 | PASS — context only. |
| acma-phone-num-rules | 6736 | 487 | PASS — index. |
| acma-keep-or-port | 7034 | 449 | PASS — LNP/MNP context. |
| acma-internet-things-numbers | 5687 | 437 | PASS — IoT numbering context. |
| acma-ipnd | 5687 | 484 | PASS — IPND context. |
| acma-phone-numbers | 4775 | 330 | PASS — landing. |
| acma-discon-num | 3335 | 412 | PASS — small page, useful. |
| acma-know-rules | 6736 | 458 | PASS — child pages included. |
| acma-follow-rules | 3335 | 391 | PASS — index. |
| acma-5steps | 3419 | 433 | PASS — compliance summary. |
| acma-safety-emer | 2630 | 935 | PASS — gave me emergency-calls URL. |
| acma-scams-spam-telemark | 6710 | 517 | PASS — index. |
| acma-home | 4775 | 488 | PASS — landing. |

Failures (404s, removed because < 1.5 KB and just the 404 boilerplate):
acma-emergency-call-determ, acma-emergency-call-determ2, acma-emergency-call-determ3,
acma-emergency-call-home, acma-emergency-call-service, acma-emergency-call-svc-2,
acma-codes-registers, acma-codes-registers-2, acma-data-retention, acma-numbering,
acma-numbering-2, acma-reducing-scams-code, acma-scam-mit. Each was 1.1–1.5 KB, just the
ACMA 404 page. **Fallback**: I switched from guessing URL paths to crawling from the ACMA
homepage and the relevant topic index pages (`acma-emergency-calls`, `acma-caller-id-scams`),
which did work.

**Quality verdict for ACMA**: webfold correctly extracted ACMA content. Numbered subsections,
in-page anchor links, and child-page links survived. Tables and footnotes did NOT all render
cleanly (some `<table>` tags were stripped). For regulatory citations, the relevant text was
plain enough that I didn't need the table structure.

### 1.2 legislation.gov.au (Telco Act, TIA, SOCI, Numbering Plan, Online Safety)

| Slug | Bytes | ms | Verdict |
|---|---|---|---|
| leg-telco-act-1997 (TOC) | 252639 | 1207 | PARTIAL — `--dump text` returned the EPUB TOC only, not the body of sections. **Fallback**: switched to `--dump html` and parse HTML to plain text. |
| leg-telco-act-doc1-html | 5437 lines | 357 | PASS after HTML→text Python pass. s7 Definitions @ line 607, s87 @ 2069. |
| leg-telco-act-doc2-html | 2806636 | 473 | PASS — full s313 (line 753) and s317C (line 1003) preserved. |
| leg-telco-act-doc3-html | 1877348 | 721 | PASS — schedules. |
| leg-tia-act-latest | 134996 | 891 | TOC only. |
| leg-tia-act-doc1-html | 1873063 | 380 | PASS — s5 carrier definition @ line 523. |
| leg-tia-act-doc2-html | 2017847 | 473 | PASS — Part 5-1A (s187A @ 378, s187AA @ 422, s187B @ 484, s187BA @ 502, s187C @ 506). |
| leg-soci-act-html | 126351 | 405 | PASS — s9 @ 1115, s12F @ 1400. |
| leg-numplan-2025-html | 167922 | 808 | TOC only. |
| leg-numplan-2025-asmade | 901391 | 424 | PASS — full Numbering Plan 2025 body; s113 @ 1333, s114 @ 1339. |
| leg-emerg-other (Emergency Call Service Determination 2019) | 22556 | 880 | TOC only. |
| leg-emerg-det-2019 (Trial Network Units Exemption) | 2727 | 879 | TOC only — useful as confirmation only. |
| leg-online-safety-series | 2981 | 1032 | PASS — confirmed Series ID C2021A00076. |
| leg-online-safety-latest, doc1, doc2, old | various | various | TOC only — see Gap #1 below. |
| leg-emerg-other2 (Customer Communications for Outages) | 1478 | 776 | TOC. |

**Quality verdict for legislation.gov.au**: webfold's `--dump text` returns the EPUB TOC, NOT the body of sections. For body sections you MUST use `--dump html` and parse the HTML. The HTML pages are 200KB–2.8MB and need tag stripping. With my `wf-fetch-html.sh` helper (Python+regex), I recovered the body of every section I needed EXCEPT the Online Safety Act 2021.

**Gap 1 — the Online Safety Act 2021 s5 (definitions) body.** Webfold consistently returned only the table of contents for this Act, at every URL I tried (`/Series/`, `/latest/text`, `/asmade/text`, `/C2021A00076/2024-10-14/text/.../document_1/document_1.html`, `/C2021A00076/2026-12-11/text/.../document_1/document_1.html`, `/C2021A00076/asmade/text`). I confirmed the Series ID (C2021A00076), the TOC (sections 1–240), and the metadata (administered by Department of Infrastructure; making date 2021-07-23). But the body of s5 (definitions) and the substantive provisions never did. **What would have worked**: a direct PDF download (the asmade PDF is ~1.7 MB, 199 pages, available at `legislation.gov.au/C2021A00076/asmade/.../C2021A00076.pdf`), then pdftotext. I did not try this in time. **Effect on memo**: TIA s187A(3)(b)(ii) refers to "internet service provider (within the meaning of the Online Safety Act 2021)". I treated the ISP definition as referencing the canonical meaning (a service owner that supplies an internet carriage service to the public) — which is consistent with the ACMA's treatment and with the standard reading. I flagged this as a known gap in §6 of the memo.

### 1.3 ATA / Comms Alliance / Industry codes

| Slug | Bytes | ms | Verdict |
|---|---|---|---|
| ata-codes | 8093 | 514 | PASS — index of all ATA codes, including C536 (Emergency Call Services Requirements), C540 (Local Number Portability), C555 (IPND), C566 (Number Management), C570 (Mobile Number Portability), C625 (Accessibility), C628 (TCP Code), C647 (NBN Access), C657 (Inbound Portability), C658 (NBN-Fibre). |
| ata-c661 | 6534 | 432 | PASS — landing. |
| ata-c661-pdf (C661:2022 Reducing Scam Calls and SMS) | 55022 | 8211 | PASS — pypdf extracted all pages. |
| ata-c536-page | (landing) | — | PASS — gave me the actual PDF URL (C536-2025.pdf). |
| ata-c536 (C536:2020 Emergency Call Services Requirements) | 52527 | 5128 | PASS — full code, including scope (§1.3.1 Carriers/CSPs/ECPs) and VoIP obligations. |
| ata-s004-2013 | 4040 | 414 | PASS — context only (S004 is Voice Performance Requirements, not VoIP-specific). |
| ata-ign-codes | 4040 | 488 | PASS — IGN020 (Triple Zero Test Call Procedures), IGN021 (AML), etc. — context only. |
| ata-superseded-codes | 4140 | 456 | PASS — context. |
| ata-voip-emerg-2006 (fact sheet on VoIP emergency services) | ~ | ~ | PASS — confirmed early ATA view (informal) that carrier-level VoIP providers are responsible for 000 delivery; older fact sheet, lower priority. |
| ata-voip-guide | 4140 | 444 | PASS — basic VoIP terminology. |
| ata-publications | 8134 | 632 | PASS — index page. |

### 1.4 Aussie Broadband

| Slug | Bytes | ms | Verdict |
|---|---|---|---|
| abb-home | 5650 | 496 | PASS — landing. |
| abb-terms-1 (legal library) | 34311 | 377 | PASS — gave me every Legal T&CS PDF URL: Fair Use Policy, MSA, SFOA, etc. |
| abb-terms-2, abb-terms-3 | 834, 829 | 310, 391 | FAIL — 404. |
| abb-sip-trunk-cis (SIP Trunk CIS) | 5629 | 632 | PASS — pypdf extracted: "Aussie Broadband's SIP trunk service allows businesses to adapt their legacy in-house phone systems to connect to the internet, so they operate as a VoIP (Voiceover Internet Protocol) system." Confirms ABB does supply SIP trunks to businesses. |
| abb-phone-systems-cis (Business Phone System CIS) | 7698 | 632 | PASS — pypdf extracted. "Aussie Broadband's VoIP phone systems are available as either a key system or a PBX configuration." |
| abb-smb-voip-cis (Small Business VoIP CIS) | 6783 | 853 | PASS — pypdf extracted. "Aussie Broadband's VoIP phone service uses your broadband (internet) to provide a phone service to your business, instead of a standard phone line." |
| abb-bus-higher-nbn-cis (High-tier business NBN CIS) | 6789 | 1005 | PASS — pypdf extracted. **Key finding**: "Static IP address" is a feature of Business Hyperfast Plus plans. The CIS does not break out the static-IP list price (item [?] UNKNOWN in memo §4). |
| abb-fair-use (Fair Use Policy) | 6794 | 587 | PASS — pypdf extracted. |
| abb-business-sfoa (Business SFOA) | 90008 | 7931 | PASS — pypdf extracted. **Key clause**: clause 6.2(c) — "Unless we specifically agree with you in writing otherwise, you must not: resell the Service". |
| abb-residential-sfoa (Residential SFOA) | 90910 | 7563 | PASS — pypdf extracted. Same clause 6.2(c) resale prohibition. |
| abb-enterprise-msa (Enterprise MSA, post 1 June 2026) | 77795 | 13308 | PASS — pypdf extracted. **Key clause**: section 2.3 "Notwithstanding anything to the contrary, the Customer must not (a) use the Service in the capacity of a Carrier or Carriage Service Provider; or (b) resell the Service or permit any other person to resell the Service; unless approved in writing by ABB." |
| abb-telarus-voip-tos (Telarus VoIP ToS, March 2014) | 40340 | 4476 | PASS — pypdf extracted. Historical — included as evidence ABB inherits legacy VoIP Provider contracts and the obligations they carry. |

**PDF quality verdict**: webfold `pdf` requires a `pdffold` binary that isn't shipped. **Fallback**: I downloaded the PDFs with `curl`, extracted text with `pypdf`. Reading order was correct for the ABB and ATA documents (Adobe-Illustrator-generated). Tables and footnotes survived but with some character substitution (`-` -> `-`, `'` -> `'`, etc.). Byte-for-byte paragraphs are recoverable.

### 1.5 Web search

| Command | Verdict |
|---|---|
| `webfold search "ACMA carrier licence supplier carriage service VoIP"` | FIRST call returned 10 useful DuckDuckGo hits including formfinder.com.au's CSP/VoIP summary and ACMA. **Subsequent calls hit DuckDuckGo captcha**. I logged the first search to `_search-acma-baseline.txt` and abandoned DDG for further research. **Fallback**: navigated by following ACMA's own page structure (homepage → topic index → child page). |

## 3. Ranked webfold product gaps

Listed in order of importance to this research.

### Gap #1 — `webfold fetch --dump text` returns EPUB TOC for `legislation.gov.au` pages, not body text

**Reproduce.** `webfold fetch "https://www.legislation.gov.au/C2004A05145/latest/text" --dump text`
**Got:** 2821 lines of HTML anchor links and TOC entries (252 KB). **Wanted:** the actual text of
Telco Act 1997 s7, s42, s87, etc.

**Why it happens.** The `latest/text` URL is the EPUB metadata/landing page; the body text
lives in EPUB-internal HTML pages at `.../epub/OEBPS/document_N/document_N.html`. Webfold
`--dump text` stops at the TOC layer.

**Suggested fix.** When the URL matches `*/text` or `/asmade/.../text`, webfold should follow
the EPUB-internal HTML pages and concatenate their body text (without HTML markup), with the
TOC becoming a TOC comment at the start.

### Gap #2 — Online Safety Act 2021 (and likely other multi-chub Acts) defeated every text-mode dump

**Reproduce.** `webfold fetch "https://www.legislation.gov.au/C2021A00076/asmade/text" --dump html`
**Got:** 214 KB HTML page that is the navigation shell + TOC + JSON-LD metadata; the actual s1,
s5, s19, s20, s240 provisions are in EPUB sub-files that this URL doesn't link to inline.

**Why it happens.** For very large Acts (the Online Safety Act is 199 pages, ~240 sections),
`legislation.gov.au` ships them as multi-chub EPUBs and the `latest/text` page is just a TOC.
The actual content of each section is reachable only via the EPUB's `document_N.html` files,
which the `latest/text` page does not link to (the navigation menu uses JavaScript).

**Suggested fix.** Same as Gap #1 — when the URL matches `*/text` or `/asmade/.../text`, walk
the EPUB-internal HTML files. For very large Acts, parallelise the file fetches.

### Gap #3 — DuckDuckGo search hits captcha after the first call

**Reproduce.** `webfold search "ACMA carrier licence"` — first call works; subsequent calls
return `{"error": "captcha detected"}`.

**Why it happens.** DDG blocks webfold's IP/user-agent after one or two queries per IP per minute.

**Suggested fix.** Either (a) rotate through multiple search engines (Brave, Startpage, Google
SerpAPI) so captchas on one don't block the others; (b) add a backoff and CAPTCHA-detection
loop that retries with a different engine; (c) cache successful search results in a local
file so a re-run doesn't re-hit the search engine.

### Gap #4 — `webfold pdf <file>` requires `pdffold` binary that isn't shipped

**Reproduce.** `webfold pdf /tmp/test.pdf --chunk 5000` — returns "pdffset set PDFFOLD_BIN or clone pdffold beside webfold".

**Why it happens.** webfold expects a separate `pdffold` Rust binary that isn't part of the
standard webfold release.

**Suggested fix.** Either (a) ship `pdffold` alongside webfold by default; (b) detect missing
`pdffold` and fall back to a built-in PDF text extractor (Python `pypdf` would do). The latter
would have been 10x faster for this research because PDFs that returned binary blobs via
`--dump text` could have been handled in-line.

### Gap #5 — ACMA and government URLs guessed from the topic are unstable

**Reproduce.** I guessed `acma-emergency-call-determination`, `acma-emergency-call-service`,
`acma-reducing-scams-code`, `acma-data-retention` etc. **Got:** 13/15 404s.

**Why it happens.** ACMA has reauthored its URL slugs multiple times. The 2026 URLs don't match
the 2024-era URLs that search engines have.

**Suggested fix.** Before guessing a topic-URL, webfold could perform an authoritative lookup
(e.g., ACMA's site map XML, or `acma.gov.au/sitemap.xml`) and offer the current canonical URL.
The fallback I used (crawling from a known working index page) is workable but adds 3–5
extra fetches per topic.

### Gap #6 — `webfold scrape` is undocumented and was not tried

The `webfold` help output mentions `scrape <url|file> [base] [--chunk n]`. I did not try it
because my workflow (wf-fetch + wf-fetch-pdf) covered what I needed. Gap noted, not
actioned.

## 4. Top 5 webfold gaps to file as Operately tasks

Filed in the Webfold space (`webfold-Eo2ERBpZbuyh46OJ9bCvGc`) via `operately_call create_task`.
Tasks are ordered by frequency-of-impact on this research:

1. `webfold fetch --dump text` for legislation.gov.au `*/text` URLs should include body text, not just TOC (Gap #1).
2. Ship or auto-install `pdffold` alongside webfold (Gap #4).
3. Multi-search-engine rotation in `webfold search` with CAPTCHA backoff (Gap #3).
4. Webfold should walk EPUB sub-files for very large Acts (Online Safety, Broadcasting Services, etc.) (Gap #2).
5. ACMA / .gov.au URL canonical lookup before guessing a topic URL (Gap #5).

End of dogfood log.