//! AI-agent readiness: what an agent can read from a page, and what the site's policies say about
//! agent use. Robots.txt policy (Content-Signal, user-action and search bots), llms.txt, AGENTS.md
//! and Markdown negotiation, text weight, answer blocks, tables without sources, WebMCP tool
//! declarations, commerce offer markup and noai tags. Most findings are advisory (`penalized:
//! false`); the others break an agent reading the page.

use std::collections::{BTreeSet, HashSet};

use super::discovery;
use super::scan::{
    attr, capped, clip, disallows_root, meta_contents, norm_words, sniff_html, start_tags,
    strip_tags, tag_name, warn, PageFacts,
};
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_rules::{header_of, is_ok};

/// Training crawlers. Their blocks are reported by the existing AI_CRAWLER_BLOCKED check.
const TRAINING_TOKENS: &[&str] = &[
    "GPTBot",
    "ClaudeBot",
    "Google-Extended",
    "CCBot",
    "Applebot-Extended",
];
/// User-action fetchers, AI search indexers and archive crawlers that robots.txt can name.
const CLASS_TOKENS: &[(&str, &str)] = &[
    ("ChatGPT-User", "user-action"),
    ("Claude-User", "user-action"),
    ("Perplexity-User", "user-action"),
    ("MistralAI-User", "user-action"),
    ("Meta-ExternalFetcher", "user-action"),
    ("OAI-SearchBot", "search"),
    ("Claude-SearchBot", "search"),
    ("DuckAssistBot", "search"),
    ("YouBot", "search"),
    ("ia_archiver", "archive"),
    ("archive.org_bot", "archive"),
];
/// Pronouns that open a sentence with no clear subject, which an answer engine cannot quote.
const PRONOUNS: &[&str] = &[
    "it", "they", "he", "she", "them", "their", "this", "that", "these", "those",
];

/// Page-level agent readiness checks.
pub(super) fn page(f: &PageFacts, out: &mut Vec<Finding>) {
    let url = Some(f.page.url.as_str());
    let lower = f.lower();
    if f.words >= 300
        && !["<main", "<article", "<section"]
            .iter()
            .any(|t| lower.contains(t))
    {
        out.push(warn(
            "GEO_SEMANTIC_HTML_MISSING",
            format!(
                "Page has {} visible words but no main, article or section element",
                f.words
            ),
            url,
            true,
        ));
    }
    if f.words >= 600 && !lower.contains("<h2") && !lower.contains("<ul") && !lower.contains("<ol")
    {
        out.push(warn(
            "GEO_CONTENT_STRUCTURE",
            format!("Page has {} visible words with no h2 heading and no list; agents find sections by headings and lists", f.words),
            url,
            true,
        ));
    }
    schema_drift(f, url, out);
    noai(f, url, out);
    token_weight(f, url, out);
    if f.content {
        answer_blocks(f, url, out);
        tables(f, url, out);
    }
    webmcp(f, url, out);
    commerce(f, url, out);
}

/// Site-wide agent checks: robots policy, llms.txt, AGENTS.md and Markdown.
pub(super) fn site(inputs: &SiteInputs, facts: &[PageFacts], out: &mut Vec<Finding>) {
    if let Some(robots) = inputs.robots_txt.as_deref() {
        content_signals(robots, out);
        class_blocks(robots, out);
    }
    llms_txt(inputs, out);
    agents_md(inputs, out);
    markdown(inputs, facts, out);
    webmcp_evidence(inputs, out);
}

/// A claim in HTML is not registration or execution evidence. Reuse the existing renderer's
/// tool registry instead of introducing a script-string detector or another browser runtime.
fn webmcp_evidence(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    for (index, page) in inputs.pages.iter().enumerate() {
        if !is_ok(page) {
            continue;
        }
        let html = capped(&page.html).to_ascii_lowercase();
        if !html.contains("webmcp") && !html.contains("toolname") && !html.contains("modelcontext")
        {
            continue;
        }
        let render = inputs.probes.render.get(index);
        if render.is_some_and(|r| r.ran && r.error.is_none() && !r.webmcp_tools.is_empty()) {
            continue;
        }
        let observation = if render.is_some_and(|r| r.ran && r.error.is_none()) {
            "Webfold's engine observed no imperative tool registrations during this load"
        } else {
            "no successful renderer observation is available"
        };
        out.push(warn("AGENT_WEBMCP_UNVERIFIED",
            format!("HTML mentions WebMCP, modelContext or a toolname attribute, but {observation}; inspect the existing WebMCP registry and invoke a real tool in a supported runtime before claiming usable browser integration"),
            Some(&page.url), false));
    }
}

/// A JSON-LD headline that the page's own title, h1 or text does not contain.
fn schema_drift(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let headlines = f.json_values("headline");
    if headlines.is_empty() {
        return;
    }
    let h1s: Vec<&str> = f
        .page
        .analysis
        .headings
        .iter()
        .filter(|h| h.level == 1)
        .map(|h| h.text.as_str())
        .collect();
    let visible = norm_words(&format!(
        "{} {} {}",
        f.page.analysis.title,
        h1s.join(" "),
        f.text
    ));
    for h in headlines {
        let want = norm_words(&h);
        if want.len() >= 5 && !visible.contains(&want) {
            let shown: String = h.chars().take(80).collect();
            out.push(warn(
                "GEO_SCHEMA_DRIFT",
                format!(
                    "JSON-LD headline \"{shown}\" does not appear in the page's title, h1 or text"
                ),
                url,
                true,
            ));
            return;
        }
    }
}

/// AI opt-out tokens (noai, noimageai, nosnippet, max-snippet:0) in the robots meta, the
/// googlebot and bingbot meta, and the X-Robots-Tag header.
fn noai(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut tags: Vec<String> =
        meta_contents(&f.page.html, &["robots", "ai", "googlebot", "bingbot"]);
    if let Some(v) = header_of(&f.page.headers, "x-robots-tag") {
        tags.push(v.to_string());
    }
    let mut found: BTreeSet<&str> = BTreeSet::new();
    for raw in &tags {
        let t = raw
            .to_ascii_lowercase()
            .replace(" :", ":")
            .replace(": ", ":");
        for token in t.split([',', ';', ' ']).filter(|s| !s.is_empty()) {
            if let Some(name) = ["noai", "noimageai", "nosnippet", "max-snippet:0"]
                .iter()
                .find(|n| **n == token)
            {
                found.insert(*name);
            }
        }
    }
    if !found.is_empty() {
        let list: Vec<&str> = found.into_iter().collect();
        out.push(warn(
            "GEO_NOAI_DECLARED",
            format!(
                "Declares AI opt-out signals: {}. noai and noimageai are advisory only; honouring them is up to each crawler",
                list.join(", ")
            ),
            url,
            false,
        ));
    }
}

/// Visible text under 15% of the HTML, or raw HTML past a 100,000-token budget. The token count
/// is bytes divided by four, a heuristic and not any model's tokenizer.
fn token_weight(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let len = capped(&f.page.html).len();
    if len < 1024 {
        return;
    }
    let ratio = f.text.len() * 100 / len;
    if ratio < 15 {
        out.push(warn(
            "AGENT_TEXT_RATIO_LOW",
            format!("Visible text is {ratio}% of the page HTML; an agent pays token cost mostly for markup, scripts and styles"),
            url,
            false,
        ));
    }
    if len / 4 > 100_000 {
        out.push(warn(
            "AGENT_TOKEN_BUDGET",
            format!("Raw HTML is about {} estimated tokens, over the 100,000-token budget for one fetch", len / 4),
            url,
            false,
        ));
    }
}

/// Question headings (h2 to h4, at least three words, ending in "?") whose first sentence below
/// them is missing, opens with a pronoun, or runs past 40 words.
fn answer_blocks(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let html = capped(&f.page.html);
    let lower = f.lower();
    let mut weak: Vec<String> = Vec::new();
    for name in ["h2", "h3", "h4"] {
        for (at, tag) in start_tags(html, name) {
            let from = at + tag.len();
            let Some(c) = lower[from..].find(&format!("</{name}")).map(|c| from + c) else {
                continue;
            };
            let end = lower[c..].find('>').map_or(lower.len(), |g| c + g + 1);
            let heading = strip_tags(clip(html, from, c));
            if !heading.ends_with('?') || heading.split_whitespace().count() < 3 {
                continue;
            }
            let next = ["<h1", "<h2", "<h3", "<h4", "<h5", "<h6"]
                .iter()
                .filter_map(|p| lower[end..].find(p))
                .min()
                .map_or(lower.len(), |i| end + i);
            let answer = strip_tags(clip(html, end, next.min(end + 3000)));
            let first = answer
                .split_inclusive(['.', '!', '?'])
                .next()
                .unwrap_or("")
                .trim();
            let first_word = first
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let first_word = first_word.trim_matches(|c: char| !c.is_alphanumeric());
            let weak_answer = first.is_empty()
                || PRONOUNS.contains(&first_word)
                || first.split_whitespace().count() > 40;
            if weak_answer {
                weak.push(heading);
            }
        }
    }
    if let Some(example) = weak.first() {
        out.push(warn(
            "AGENT_ANSWER_BLOCK_WEAK",
            format!(
                "{} question heading(s) lack a short, self-contained first sentence, e.g. \"{example}\"",
                weak.len()
            ),
            url,
            false,
        ));
    }
}

/// Data tables of three or more rows, and figures holding a chart, that name no source in or
/// within 400 bytes of them.
fn tables(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let html = capped(&f.page.html);
    let lower = f.lower();
    let mut unsourced = 0usize;
    for (name, is_table) in [("table", true), ("figure", false)] {
        for (at, _) in start_tags(html, name) {
            let Some(c) = lower[at..].find(&format!("</{name}")).map(|c| at + c) else {
                continue;
            };
            let end = lower[c..].find('>').map_or(lower.len(), |g| c + g + 1);
            let block = &lower[at..end];
            let qualifies = if is_table {
                block.matches("<tr").count() >= 3 && !block.contains("role=\"presentation\"")
            } else {
                block.contains("<svg") || block.contains("<canvas")
            };
            if !qualifies {
                continue;
            }
            let around = clip(&lower, at.saturating_sub(400), end + 400);
            let sourced = ["source", "credit", "via ", "according to", "courtesy", "©"]
                .iter()
                .any(|w| around.contains(w));
            if !sourced {
                unsourced += 1;
            }
        }
    }
    if unsourced > 0 {
        out.push(warn(
            "AGENT_TABLE_SOURCE_MISSING",
            format!("{unsourced} data table(s) or chart(s) name no source in or beside them"),
            url,
            false,
        ));
    }
}

/// Legacy declarative hints only (not registration/execution proof): `toolname` on a form,
/// a 1-to-64 character name of letters, digits,
/// `_`, `.` or `-`, a non-empty `tooldescription`, and no name used twice on the page.
fn webmcp(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut problems: Vec<String> = Vec::new();
    let mut names: HashSet<String> = HashSet::new();
    for (_, tag) in start_tags(&f.page.html, "") {
        let Some(name) = attr(tag, "toolname") else {
            continue;
        };
        let element = tag_name(tag);
        if element != "form" {
            problems.push(format!(
                "toolname \"{name}\" is set on <{element}>, not a form"
            ));
            continue;
        }
        let name = name.trim().to_string();
        if name.is_empty()
            || name.len() > 64
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
        {
            problems.push(format!(
                "toolname \"{name}\" is not 1 to 64 letters, digits, _ . or -"
            ));
        }
        match attr(tag, "tooldescription") {
            Some(d) if !d.trim().is_empty() => {}
            _ => problems.push(format!("tool \"{name}\" has no tooldescription")),
        }
        if !names.insert(name.clone()) {
            problems.push(format!("toolname \"{name}\" is used by more than one form"));
        }
    }
    if !problems.is_empty() {
        out.push(warn(
            "AGENT_WEBMCP_INVALID",
            format!("Legacy WebMCP form hints are invalid: {}; these attributes do not establish imperative registration or successful tool execution", problems.join("; ")),
            url,
            false,
        ));
    }
}

/// A Product page's offer must declare price, currency, availability, shipping, a return policy
/// and an identifier. Read as keys present anywhere in the page's JSON-LD.
fn commerce(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    if !f.has_type(&["Product", "ProductGroup"]) {
        return;
    }
    let fields: [(&str, bool); 6] = [
        ("price", f.has_key("price")),
        ("priceCurrency", f.has_key("priceCurrency")),
        ("availability", f.has_key("availability")),
        ("shippingDetails", f.has_key("shippingDetails")),
        (
            "return policy",
            f.has_key("hasMerchantReturnPolicy") || f.has_type(&["MerchantReturnPolicy"]),
        ),
        (
            "identifier",
            [
                "gtin",
                "gtin8",
                "gtin12",
                "gtin13",
                "gtin14",
                "mpn",
                "sku",
                "productID",
            ]
            .iter()
            .any(|k| f.has_key(k)),
        ),
    ];
    let missing: Vec<&str> = fields
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(n, _)| *n)
        .collect();
    if !missing.is_empty() {
        out.push(warn(
            "AGENT_COMMERCE_OFFER_INCOMPLETE",
            format!(
                "Offer is missing {} of 6 fields a shopping agent needs: {}",
                missing.len(),
                missing.join(", ")
            ),
            url,
            true,
        ));
    }
}

/// Content-Signal lines of robots.txt: syntax (keys search, ai-input, ai-train with yes or no, and
/// use with immediate, reference or full) and a conflict with blocked training crawlers.
fn content_signals(robots: &str, out: &mut Vec<Finding>) {
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    let mut seen = false;
    for line in robots.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some(rest) = strip_ci(line, "content-signal:") else {
            continue;
        };
        seen = true;
        for token in rest.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            let parsed = token
                .split_once('=')
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()));
            let valid = match &parsed {
                Some((k, v)) => match k.as_str() {
                    "search" | "ai-input" | "ai-train" => v == "yes" || v == "no",
                    "use" => matches!(v.as_str(), "immediate" | "reference" | "full"),
                    _ => false,
                },
                None => false,
            };
            match parsed {
                Some(p) if valid => pairs.push(p),
                _ => bad.push(token.to_string()),
            }
        }
    }
    if !seen {
        return;
    }
    if !bad.is_empty() {
        out.push(warn(
            "AGENT_CONTENT_SIGNAL_INVALID",
            format!(
                "Content-Signal has invalid syntax: {}. Valid form is key=value pairs using search, ai-input or ai-train with yes or no",
                bad.join("; ")
            ),
            None,
            false,
        ));
    }
    let trains = pairs
        .iter()
        .any(|(k, v)| k.as_str() == "ai-train" && v.as_str() == "yes");
    let blocked: Vec<&str> = TRAINING_TOKENS
        .iter()
        .copied()
        .filter(|t| disallows_root(robots, t))
        .collect();
    if trains && !blocked.is_empty() {
        out.push(warn(
            "AGENT_CONTENT_SIGNAL_CONFLICT",
            format!(
                "Content-Signal declares ai-train=yes while robots.txt disallows {} from the site root",
                blocked.join(", ")
            ),
            None,
            false,
        ));
    }
}

/// The line with `prefix` removed when it starts with it, ignoring ASCII case.
fn strip_ci<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let head = line.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &line[prefix.len()..])
}

/// User-action fetchers, AI search indexers and archive crawlers that robots.txt disallows from
/// the root. A wildcard block is the robots rule's finding, so nothing is reported then.
fn class_blocks(robots: &str, out: &mut Vec<Finding>) {
    if disallows_root(robots, "*") {
        return;
    }
    let blocked: Vec<String> = CLASS_TOKENS
        .iter()
        .filter(|(t, _)| disallows_root(robots, t))
        .map(|(t, c)| format!("{t} ({c})"))
        .collect();
    if !blocked.is_empty() {
        out.push(warn(
            "AGENT_AI_CRAWLER_CLASS_BLOCKED",
            format!(
                "robots.txt disallows {} from the site root; the training-crawler check does not cover these",
                blocked.join(", ")
            ),
            None,
            false,
        ));
    }
}

/// llms.txt served as an HTML app shell, or a file with no H1 title or no Markdown links.
fn llms_txt(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    if let Some(full) = discovery::well_known(inputs, "/llms-full.txt") {
        if full.error.is_none()
            && (200..300).contains(&full.status)
            && sniff_html(&full.body_prefix)
        {
            out.push(warn(
                "GEO_LLMS_TXT_HTML_FALLBACK",
                format!("{} returns 200 with an HTML page, not Markdown (an app-shell fallback); agents get no full-text index", full.url),
                None,
                true,
            ));
        }
    }
    let Some(p) = inputs
        .probes
        .llms_txt
        .as_ref()
        .filter(|p| (200..300).contains(&p.status))
    else {
        return;
    };
    if sniff_html(&p.body) {
        out.push(warn(
            "GEO_LLMS_TXT_HTML_FALLBACK",
            format!("{} returns 200 with an HTML page, not Markdown (an app-shell fallback); agents get no curated index", p.url),
            None,
            true,
        ));
        return;
    }
    let mut notes: Vec<&str> = Vec::new();
    let first = p
        .body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if !first
        .strip_prefix("# ")
        .is_some_and(|t| !t.trim().is_empty())
    {
        notes.push("missing H1 title (should start with `# Name`)");
    }
    if !p.body.contains("](") {
        notes.push("no Markdown links found");
    }
    if !notes.is_empty() {
        out.push(warn(
            "GEO_LLMS_TXT_FORMAT",
            format!("llms.txt format notes: {}", notes.join("; ")),
            None,
            false,
        ));
    }
}

/// AGENTS.md at /agents.md and /AGENTS.md (both probed): an HTML fallback, or missing on a site
/// that publishes llms.txt. Only a 404 or 410 on every probed spelling counts as missing.
fn agents_md(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let mut candidates: Vec<(String, u16, String)> = Vec::new();
    if let Some(p) = inputs.probes.agents_md.as_ref() {
        candidates.push((p.url.clone(), p.status, p.body.clone()));
    }
    if let Some(f) = discovery::well_known(inputs, "/AGENTS.md").filter(|f| f.error.is_none()) {
        candidates.push((f.url.clone(), f.status, f.body_prefix.clone()));
    }
    if candidates.is_empty() {
        return;
    }
    if let Some((url, _, _)) = candidates
        .iter()
        .find(|(_, s, b)| (200..300).contains(s) && sniff_html(b))
    {
        out.push(warn(
            "GEO_AGENTS_MD",
            format!("{url} returns 200 with an HTML page, not AGENTS.md (an app-shell fallback)"),
            None,
            false,
        ));
        return;
    }
    if candidates.iter().any(|(_, s, _)| (200..300).contains(s)) {
        return;
    }
    let llms_present = inputs
        .probes
        .llms_txt
        .as_ref()
        .is_some_and(|l| (200..300).contains(&l.status) && !sniff_html(&l.body));
    let all_missing = candidates.iter().all(|(_, s, _)| matches!(s, 404 | 410));
    if all_missing && llms_present {
        out.push(warn(
            "GEO_AGENTS_MD",
            "No AGENTS.md at /agents.md or /AGENTS.md on a site that publishes llms.txt; a developer-facing site usually ships one",
            None,
            false,
        ));
    }
}

/// Markdown negotiation on the homepage: a server error to `Accept: text/markdown`, or no Markdown
/// served and none advertised. Also the inner pages, which must advertise a Markdown alternate.
fn markdown(inputs: &SiteInputs, facts: &[PageFacts], out: &mut Vec<Finding>) {
    let start_ok = inputs.pages.first().is_some_and(is_ok);
    let twin = discovery::start_twin_served(inputs);
    if let Some(p) = inputs.probes.markdown.as_ref() {
        let served = (200..300).contains(&p.status)
            && header_of(&p.headers, "content-type")
                .is_some_and(|c| c.to_ascii_lowercase().contains("markdown"));
        if (500..600).contains(&p.status) {
            if start_ok {
                out.push(warn(
                    "GEO_MARKDOWN_NEGOTIATION_ERROR",
                    format!("Homepage returns HTTP {} to Accept: text/markdown, so agents that negotiate Markdown get a server error instead of content", p.status),
                    None,
                    true,
                ));
            }
        } else if !served && !twin {
            let advertised = inputs
                .pages
                .first()
                .is_some_and(|s| advertises_markdown(&s.html, &s.headers));
            if !advertised {
                out.push(warn(
                    "GEO_MARKDOWN_UNAVAILABLE",
                    format!("Homepage serves no Markdown: Accept: text/markdown returned HTTP {} and no Markdown alternate is advertised", p.status),
                    None,
                    false,
                ));
            }
        }
    }
    let inner: Vec<&PageFacts> = facts.iter().filter(|f| f.path != "/").collect();
    if !inner.is_empty()
        && !inner
            .iter()
            .any(|f| advertises_markdown(&f.page.html, &f.page.headers))
    {
        let note = if twin {
            "the start page's .md twin is served, so only the link is missing"
        } else {
            "no .md twin of the start page is served either"
        };
        out.push(warn(
            "GEO_MARKDOWN_PAGE_NOT_ADVERTISED",
            format!("None of the {} crawled inner page(s) advertises a Markdown version (rel=alternate, type=text/markdown); {note}", inner.len()),
            None,
            false,
        ));
    }
}

/// Whether a page advertises a Markdown version, by a `Link` header or a `<link rel=alternate>`.
fn advertises_markdown(html: &str, headers: &[(String, String)]) -> bool {
    header_of(headers, "link").is_some_and(|l| l.to_ascii_lowercase().contains("text/markdown"))
        || start_tags(html, "link").iter().any(|(_, t)| {
            attr(t, "type").is_some_and(|v| v.eq_ignore_ascii_case("text/markdown"))
                && attr(t, "rel").is_some_and(|r| r.to_ascii_lowercase().contains("alternate"))
        })
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{codes, page, site};
    use crate::seo_rules::Probe;

    fn long_text(words: usize) -> String {
        "word ".repeat(words)
    }

    #[test]
    fn semantic_and_structure_checks_on_long_pages() {
        let bare = format!("<html><body><div>{}</div></body></html>", long_text(700));
        let c = codes(&site(vec![page("https://x.test/", &bare)]));
        assert!(c.contains(&"GEO_SEMANTIC_HTML_MISSING"));
        assert!(c.contains(&"GEO_CONTENT_STRUCTURE"));

        let good = format!(
            "<html><body><main><h2>A</h2><ul><li>x</li></ul>{}</main></body></html>",
            long_text(700)
        );
        let c = codes(&site(vec![page("https://x.test/", &good)]));
        assert!(!c.contains(&"GEO_SEMANTIC_HTML_MISSING"));
        assert!(!c.contains(&"GEO_CONTENT_STRUCTURE"));
    }

    #[test]
    fn schema_headline_must_appear_on_the_page() {
        let drift = "<script type=\"application/ld+json\">{\"@type\": \"Article\", \"headline\": \"Completely different headline\"}</script><main>Plain body text.</main>";
        assert!(codes(&site(vec![page("https://x.test/", drift)])).contains(&"GEO_SCHEMA_DRIFT"));
        let matched = "<html><head><title>Completely different headline</title></head><body><script type=\"application/ld+json\">{\"@type\": \"Article\", \"headline\": \"Completely different headline\"}</script></body></html>";
        assert!(!codes(&site(vec![page("https://x.test/", matched)])).contains(&"GEO_SCHEMA_DRIFT"));
    }

    #[test]
    fn noai_tags_are_reported_not_penalised() {
        let html = "<meta name=\"robots\" content=\"noai, noimageai\"><main>x</main>";
        let p = page("https://x.test/", html);
        let inputs = site(vec![p.clone()]);
        let found: Vec<_> = crate::seo_rules::geo::page_checks(&inputs, &p, true)
            .into_iter()
            .filter(|f| f.code == "GEO_NOAI_DECLARED")
            .collect();
        assert_eq!(found.len(), 1);
        assert!(!found[0].penalized);
        let plain = page("https://x.test/", "<main>x</main>");
        assert!(!codes(&site(vec![plain])).contains(&"GEO_NOAI_DECLARED"));
    }

    #[test]
    fn llms_txt_html_fallback_and_format() {
        let mut inputs = site(vec![page("https://x.test/", "<main>x</main>")]);
        inputs.probes.llms_txt = Some(Probe {
            url: "https://x.test/llms.txt".into(),
            status: 200,
            headers: vec![],
            body: "<!doctype html><html></html>".into(),
        });
        assert!(codes(&inputs).contains(&"GEO_LLMS_TXT_HTML_FALLBACK"));

        inputs.probes.llms_txt = Some(Probe {
            url: "https://x.test/llms.txt".into(),
            status: 200,
            headers: vec![],
            body: "# Site\n\n- [Docs](https://x.test/docs)\n".into(),
        });
        let c = codes(&inputs);
        assert!(!c.contains(&"GEO_LLMS_TXT_HTML_FALLBACK"));
        assert!(!c.contains(&"GEO_LLMS_TXT_FORMAT"));

        inputs.probes.llms_txt = Some(Probe {
            url: "https://x.test/llms.txt".into(),
            status: 200,
            headers: vec![],
            body: "just text".into(),
        });
        assert!(codes(&inputs).contains(&"GEO_LLMS_TXT_FORMAT"));
    }

    #[test]
    fn content_signal_syntax_and_conflict() {
        let mut inputs = site(vec![page("https://x.test/", "<main>x</main>")]);
        inputs.robots_txt =
            Some("User-agent: *\nContent-Signal: search=yes, ai-train=maybe\n".into());
        assert!(codes(&inputs).contains(&"AGENT_CONTENT_SIGNAL_INVALID"));

        inputs.robots_txt =
            Some("Content-Signal: ai-train=yes\nUser-agent: GPTBot\nDisallow: /\n".into());
        assert!(codes(&inputs).contains(&"AGENT_CONTENT_SIGNAL_CONFLICT"));
    }

    #[test]
    fn user_action_bots_blocked_unless_wildcard_block() {
        let mut inputs = site(vec![page("https://x.test/", "<main>x</main>")]);
        inputs.robots_txt = Some("User-agent: Claude-User\nDisallow: /\n".into());
        assert!(codes(&inputs).contains(&"AGENT_AI_CRAWLER_CLASS_BLOCKED"));

        inputs.robots_txt = Some("User-agent: *\nDisallow: /\n".into());
        assert!(!codes(&inputs).contains(&"AGENT_AI_CRAWLER_CLASS_BLOCKED"));
    }

    #[test]
    fn text_weight_and_answer_blocks() {
        let heavy = format!(
            "<html><body><main>Hi</main>{}</body></html>",
            "<div class=\"a-very-long-utility-class-name another-long-utility-class\">pad</div>"
                .repeat(200)
        );
        assert!(
            codes(&site(vec![page("https://x.test/", &heavy)])).contains(&"AGENT_TEXT_RATIO_LOW")
        );

        let weak = "<main><h2>What is it?</h2><p>It is a tool for things.</p><h2>x</h2></main>";
        let c = codes(&site(vec![page("https://x.test/blog/a", weak)]));
        assert!(c.contains(&"AGENT_ANSWER_BLOCK_WEAK"));

        let strong = "<main><h2>What is a widget?</h2><p>Widgets are small tools for fixing things.</p><h2>x</h2></main>";
        let c = codes(&site(vec![page("https://x.test/blog/a", strong)]));
        assert!(!c.contains(&"AGENT_ANSWER_BLOCK_WEAK"));
    }

    #[test]
    fn tables_need_a_source() {
        let table =
            "<main><table><tr><td>a</td></tr><tr><td>b</td></tr><tr><td>c</td></tr></table></main>";
        assert!(codes(&site(vec![page("https://x.test/blog/t", table)]))
            .contains(&"AGENT_TABLE_SOURCE_MISSING"));
        let sourced = "<main><table><tr><td>a</td></tr><tr><td>b</td></tr><tr><td>c</td></tr></table><p>Source: ONS</p></main>";
        assert!(!codes(&site(vec![page("https://x.test/blog/t", sourced)]))
            .contains(&"AGENT_TABLE_SOURCE_MISSING"));
    }

    #[test]
    fn webmcp_and_commerce_markup() {
        let bad = "<form toolname=\"bad name!\"><input name=\"q\"></form>";
        assert!(codes(&site(vec![page("https://x.test/", bad)])).contains(&"AGENT_WEBMCP_INVALID"));
        let ok = "<form toolname=\"search_docs\" tooldescription=\"Search the docs\"><input name=\"q\"></form>";
        assert!(!codes(&site(vec![page("https://x.test/", ok)])).contains(&"AGENT_WEBMCP_INVALID"));

        let thin = "<script type=\"application/ld+json\">{\"@type\": \"Product\", \"name\": \"Mug\", \"offers\": {\"price\": \"9\"}}</script><main>Mug</main>";
        assert!(codes(&site(vec![page("https://x.test/p", thin)]))
            .contains(&"AGENT_COMMERCE_OFFER_INCOMPLETE"));
        let full = "<script type=\"application/ld+json\">{\"@type\": \"Product\", \"sku\": \"1\", \"offers\": {\"price\": \"9\", \"priceCurrency\": \"USD\", \"availability\": \"InStock\", \"shippingDetails\": {}, \"hasMerchantReturnPolicy\": {}}}</script><main>Mug</main>";
        assert!(!codes(&site(vec![page("https://x.test/p", full)]))
            .contains(&"AGENT_COMMERCE_OFFER_INCOMPLETE"));
    }

    #[test]
    fn webmcp_claim_needs_an_observed_registry_not_just_prose_or_forms() {
        use crate::seo_probe::render::{RenderFacts, WebMcpToolFact};
        let mut input = site(vec![page("https://x.test/", "<main>WebMCP support</main>")]);
        assert!(codes(&input).contains(&"AGENT_WEBMCP_UNVERIFIED"));
        input.probes.render.push(RenderFacts {
            ran: true,
            ..Default::default()
        });
        assert!(codes(&input).contains(&"AGENT_WEBMCP_UNVERIFIED"));
        input.probes.render[0].webmcp_tools.push(WebMcpToolFact {
            name: "read_docs".into(),
            ..Default::default()
        });
        assert!(!codes(&input).contains(&"AGENT_WEBMCP_UNVERIFIED"));
        input.probes.render[0].error = Some("runtime failed".into());
        assert!(codes(&input).contains(&"AGENT_WEBMCP_UNVERIFIED"));
        input.pages[0].html = "<main>Ordinary page</main>".into();
        assert!(!codes(&input).contains(&"AGENT_WEBMCP_UNVERIFIED"));
    }

    #[test]
    fn markdown_negotiation_and_advertising() {
        let mut inputs = site(vec![page("https://x.test/", "<main>x</main>")]);
        inputs.probes.markdown = Some(Probe {
            url: "https://x.test/".into(),
            status: 500,
            headers: vec![],
            body: String::new(),
        });
        assert!(codes(&inputs).contains(&"GEO_MARKDOWN_NEGOTIATION_ERROR"));

        inputs.probes.markdown = Some(Probe {
            url: "https://x.test/".into(),
            status: 200,
            headers: vec![("Content-Type".into(), "text/html".into())],
            body: String::new(),
        });
        assert!(codes(&inputs).contains(&"GEO_MARKDOWN_UNAVAILABLE"));

        let inner = site(vec![
            page("https://x.test/", "<main>x</main>"),
            page("https://x.test/about", "<main>About</main>"),
        ]);
        assert!(codes(&inner).contains(&"GEO_MARKDOWN_PAGE_NOT_ADVERTISED"));
        let advertised = site(vec![
            page("https://x.test/", "<main>x</main>"),
            page("https://x.test/about", "<link rel=\"alternate\" type=\"text/markdown\" href=\"/about.md\"><main>About</main>"),
        ]);
        assert!(!codes(&advertised).contains(&"GEO_MARKDOWN_PAGE_NOT_ADVERTISED"));
    }

    #[test]
    fn agents_md_html_fallback_is_flagged() {
        let mut inputs = site(vec![page("https://x.test/", "<main>x</main>")]);
        inputs.probes.agents_md = Some(Probe {
            url: "https://x.test/agents.md".into(),
            status: 200,
            headers: vec![],
            body: "<html></html>".into(),
        });
        assert!(codes(&inputs).contains(&"GEO_AGENTS_MD"));
    }

    #[test]
    fn raw_html_past_the_token_budget_is_flagged() {
        let huge = format!(
            "<html><body><main>Hi</main>{}</body></html>",
            "<div>x</div>".repeat(40_000)
        );
        assert!(codes(&site(vec![page("https://x.test/", &huge)])).contains(&"AGENT_TOKEN_BUDGET"));
        let small = "<html><body><main>Hi</main></body></html>";
        assert!(!codes(&site(vec![page("https://x.test/", small)])).contains(&"AGENT_TOKEN_BUDGET"));
    }
}
