#!/usr/bin/env python3
"""Write data/sources.json: one record per source (used, reviewed-not-used, excluded). Fields are what was observed on 2026-11-12;
robots/status values are copied from the acquisition log (stage 'robots'/'permission'), not remembered."""
import json, pathlib
ROOT = pathlib.Path(__file__).resolve().parent.parent
log = [json.loads(l) for l in open(ROOT / "data/acquisition-log.jsonl")]
def probe(url):
    for r in log:
        if r.get("url") == url and r.get("method") == "GET": return {"url": url, "status": r.get("status"), "bytes": r.get("bytes"), "sha256": r.get("sha256"), "ts": r.get("ts"), "error": r.get("error")}
    return None
CHECKED = "2026-11-12"
S = []
S.append({"id": "frl-api", "name": "Federal Register of Legislation: Legislation Public API", "operator": "Office of Parliamentary Counsel (Commonwealth)", "status": "used",
  "base_url": "https://api.prod.legislation.gov.au/v1/", "access": "API (OData, no credentials, no key)",
  "licence": {"name": "Creative Commons Attribution 4.0 International", "text_link": "https://www.legislation.gov.au/terms-of-use", "legalcode": "https://creativecommons.org/licenses/by/4.0/",
              "scope_note": "All content except the Commonwealth Coat of Arms and material identified as third-party copyright. The page was read on 2026-11-12 with a headless browser (three page loads: the home page for its links, a path that 404ed inside the application, and /terms-of-use; the Register is a JavaScript application, so curl returns an empty shell). Those loads and two earlier curl requests (the same application shell) are NOT in acquisition-log.jsonl, which starts with the logger; retained excerpt: data/licence-snapshots/frl-terms-of-use.2026-11-12.txt.",
              "attribution_wording": "Sourced from the Federal Register of Legislation at [full date of download]. For the latest information on Australian Government law please go to https://www.legislation.gov.au. (if changed: 'Based on content from the Federal Register of Legislation at [date]. ...')"},
  "api_terms": {"swagger_ui": probe("https://api.prod.legislation.gov.au/swagger/index.html"), "swagger_json": probe("https://api.prod.legislation.gov.au/swagger/v1/swagger.json"),
                "statement": "The OpenAPI document is titled 'Legislation Public API' and names termsOfService https://www.legislation.gov.au/Content/Disclaimer (that URL now serves the same single-page application as every other path; the Register's current terms are at /terms-of-use). No request limit is published in the document. API requests were spaced >= 1.5 s inside each acquire.py process; across separate processes the logged minimum start-to-start gap was 0.94 s (3 gaps under 1.5 s; data/rate-spacing.json)."},
  "robots": {"host": "www.legislation.gov.au", "probe": probe("https://www.legislation.gov.au/robots.txt"), "rules": "User-agent: * / Crawl-delay: 10 / Disallow: /assets/ / Sitemap: /sitemap.xml",
             "api_host_robots": probe("https://api.prod.legislation.gov.au/robots.txt"), "note": "api.prod.legislation.gov.au has no robots.txt (404). The three logged requests to www.legislation.gov.au (robots.txt, sitemap.xml, the /Content/Disclaimer URL) were at least 21 s apart; the headless loads and curl requests listed above were made outside the logger and their spacing was not measured."},
  "permission_required": False, "permission_granted_by": "not applicable: published open licence (CC BY 4.0) and a public, unauthenticated API; no one was asked and no one granted anything beyond the published terms", "date_checked": CHECKED,
  "slice": "every Register title whose name contains 'Census and Statistics' (46 titles); Primary documents (PDF, Word, EPUB) of every version; Explanatory Statements not fetched",
  "client": "webfold-demo-research/0.1 (public-documents provenance demo; contact via repository webfold-ai/webfold-bench)"})
S.append({"id": "abs", "name": "Australian Bureau of Statistics: Consumer Price Index, Australia (release pages and Table 1 workbook)", "operator": "Australian Bureau of Statistics", "status": "used",
  "base_url": "https://www.abs.gov.au/statistics/economy/price-indexes-and-inflation/consumer-price-index-australia/", "access": "scrape of public release pages + direct download links printed on those pages (no API)",
  "licence": {"name": "Creative Commons Attribution 4.0 International", "text_link": "https://www.abs.gov.au/website-privacy-copyright-and-disclaimer", "probe": probe("https://www.abs.gov.au/website-privacy-copyright-and-disclaimer"),
              "scope_note": "All material on the website except the Coat of Arms, ABS logo, trade-marked material, unit record data, third-party content and some brand artwork.", "attribution_wording": "Source: Australian Bureau of Statistics (attribute to the ABS, link to the licence, indicate changes)"},
  "robots": {"host": "www.abs.gov.au", "probe": probe("https://www.abs.gov.au/robots.txt"), "rules": "Allows pages and files; Disallow: /core/, /profiles/, /full, /section and URLs ending /print. None of those were requested. ABS publishes no crawl delay; the logged minimum start-to-start gap to this host was 0.62 s (separate processes)."},
  "permission_required": False, "permission_granted_by": "not applicable: published CC BY 4.0", "date_checked": CHECKED, "slice": "release pages for the September 2026 and August 2026 reference periods and each release's Table 1 (640101.xlsx)",
  "client": "webfold-demo-research/0.1 (public-documents provenance demo; contact via repository webfold-ai/webfold-bench)"})
S.append({"id": "oalc", "name": "Open Australian Legal Corpus (Hugging Face)", "operator": "Umar Butler / Isaacus", "status": "reviewed, not ingested", "access": "dataset card read via the Hugging Face raw file URL",
  "licence": {"name": "'other': the corpus is CC BY 4.0 as a collection; each document keeps its source's licence (see its LICENCE.md)", "text_link": "https://huggingface.co/datasets/isaacus/open-australian-legal-corpus/blob/main/LICENCE.md", "probe": probe("https://huggingface.co/datasets/umarbutler/open-australian-legal-corpus/raw/main/README.md")},
  "robots": {"host": "huggingface.co", "probe": probe("https://huggingface.co/robots.txt"), "rules": "User-agent: * Allow: /"},
  "permission_required": "per source (see the card)", "permission_granted_by": "unknown for individual sources: not relied on", "date_checked": CHECKED,
  "why_not_used": "It holds plain text, not the original files, so it cannot demonstrate native/scanned PDF, DOCX/RTF or XLSX routes or an acquisition log; the demo's own acquisition from the Register avoids depending on a secondary copy. It is cited only as prior art on building such a collection (no claim here depends on it)."})
EX = [
 ("data.gov.au", "https://data.gov.au/robots.txt", "robots.txt is 'User-agent: * Disallow: /' (every path, including its catalogue API on the same host)", "excluded: robots forbids all crawling; no workaround (datasets hosted by agencies were not discovered through it)"),
 ("www.legislation.act.gov.au", "https://www.legislation.act.gov.au/robots.txt", "Disallow: /View/ /html/ /Content/ /results (the document download paths); Crawl-delay 10", "excluded: the document paths are disallowed for crawlers"),
 ("www.fwc.gov.au", "https://www.fwc.gov.au/robots.txt", "Disallow: /documents/ (where decisions and awards are published)", "excluded: the document path is disallowed"),
 ("www.aph.gov.au", "https://www.aph.gov.au/robots.txt", "HTTP 403 to this client on the robots.txt request", "excluded: blocked; permission unknown; not circumvented"),
 ("legislation.nsw.gov.au", "https://legislation.nsw.gov.au/robots.txt", "HTTP 403 to this client on the robots.txt request", "excluded: blocked; permission unknown; not circumvented"),
 ("www.oaic.gov.au", "https://www.oaic.gov.au/robots.txt", "robots.txt request failed (an earlier probe in this session met a Cloudflare challenge, HTTP 403; the logged request was cut off)", "excluded: automated access challenged; permission unknown; not circumvented"),
 ("www.fairwork.gov.au", "https://www.fairwork.gov.au/robots.txt", "no response (connection closed by the proxy tunnel)", "excluded: unreachable; permission unknown"),
]
for host, url, rule, why in EX:
    S.append({"id": "excluded:" + host, "name": host, "status": "excluded", "robots": {"host": host, "probe": probe(url), "observed": rule}, "permission_required": "unknown", "permission_granted_by": "unknown (not asked)", "date_checked": CHECKED, "why_not_used": why, "content_fetched": False})
S.append({"id": "excluded:austlii", "name": "AustLII (austlii.edu.au)", "status": "excluded", "why_not_used": "excluded by rule (the brief excludes AustLII); its terms were not read, nothing was probed or fetched", "permission_required": "yes (unknown whether obtainable)", "permission_granted_by": "unknown", "date_checked": CHECKED, "content_fetched": False})
S.append({"id": "fixture:aspnet", "name": "Controlled ASP.NET-Web-Forms-style portal fixture (acquisition-v1 track)", "status": "FIXTURE, not a live source", "access": "local fixture", "licence": {"name": "Apache-2.0 (this repository)"}, "permission_required": False, "date_checked": CHECKED, "note": "see data/fixture-stateful.json"})
S.append({"id": "gallery:generated", "name": "Conversion gallery: files generated by bench/tests/formats-fidelity-v1/harness/gen_corpus.py", "status": "synthetic, NOT Australian public documents", "licence": {"name": "Apache-2.0 (webfold)"}, "permission_required": False, "date_checked": CHECKED})
json.dump(S, open(ROOT / "data/sources.json", "w"), indent=1)
print(len(S))
