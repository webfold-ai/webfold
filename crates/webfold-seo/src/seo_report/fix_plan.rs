//! The fix-artifact generator over one audit: the artefacts a person reviews and then deploys,
//! written only under one directory and never into the site (a behavioral port of the source
//! suite's `fix_plan.py`; everyinfra/seo-skills; see ATTRIBUTION.md). The estimate that goes with
//! them is `health::fix_estimate`.
//!
//! Six categories, each a pure function of the audit's facts (`View`): robots (a full template
//! when robots.txt is unreachable, an append block when a search or answer bot is blocked;
//! blocking a training crawler is an authorization decision and generates nothing), llms (a
//! skeleton when llms.txt is missing or malformed), schema (a WebSite and Organization snippet
//! when the base entities are missing; FAQPage is not generated), meta (the missing tags of the
//! home page, existing values escaped), ai_discovery (optional, off by default) and content (a
//! rewrite outline when the home page's content signals are weak). The dry run is a preview of
//! each artefact's first lines; `apply` writes bare file names under `seo-fixes/`.

use std::path::{Path, PathBuf};

use crate::crawl_plan::Robots;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs, SiteReport};

/// The categories, in the order the source generates them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Robots,
    Llms,
    Schema,
    Meta,
    AiDiscovery,
    Content,
}

impl Category {
    pub const ALL: &'static [Category] = &[
        Category::Robots,
        Category::Llms,
        Category::Schema,
        Category::Meta,
        Category::AiDiscovery,
        Category::Content,
    ];

    /// The categories `build` generates unless told otherwise: everything but the experimental
    /// discovery endpoint.
    pub const DEFAULT_ON: &'static [Category] = &[
        Category::Robots,
        Category::Llms,
        Category::Schema,
        Category::Meta,
        Category::Content,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Category::Robots => "robots",
            Category::Llms => "llms",
            Category::Schema => "schema",
            Category::Meta => "meta",
            Category::AiDiscovery => "ai_discovery",
            Category::Content => "content",
        }
    }

    /// The category's name as `--only` spells it.
    pub fn parse(name: &str) -> Option<Category> {
        Category::ALL
            .iter()
            .copied()
            .find(|c| c.name() == name.trim())
    }
}

/// What a person does with an artefact: create the file, append it to an existing one, or paste
/// the snippet into the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Create,
    Append,
    Snippet,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::Create => "create",
            Action::Append => "append",
            Action::Snippet => "snippet",
        }
    }
}

/// One artefact: five fields, as the source's `FixItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixItem {
    pub category: Category,
    pub description: String,
    pub content: String,
    /// A bare file name: the artefact is written under the fixes directory and nowhere else.
    pub file_name: String,
    pub action: Action,
}

impl FixItem {
    /// A bare file name only: no directory part, not `.` or `..`.
    pub fn new(
        category: Category,
        description: impl Into<String>,
        content: impl Into<String>,
        file_name: impl Into<String>,
        action: Action,
    ) -> Result<FixItem, String> {
        let file_name = file_name.into();
        if file_name.is_empty()
            || file_name.contains(['/', '\\'])
            || Path::new(&file_name).components().count() != 1
            || matches!(file_name.as_str(), "." | "..")
        {
            return Err(format!(
                "file_name must be a bare file name, written under {FIX_DIR}/: {file_name:?}"
            ));
        }
        Ok(FixItem {
            category,
            description: description.into(),
            content: content.into(),
            file_name,
            action,
        })
    }
}

/// The directory `apply` writes under, relative to the working directory. Never a site file.
pub const FIX_DIR: &str = "seo-fixes";
/// Lines of each artefact a dry run previews.
pub const PREVIEW_LINES: usize = 30;

/// The first `limit` lines, then a count of the rest; the whole text when it is shorter.
pub fn preview(content: &str, limit: usize) -> String {
    let lines: Vec<&str> = content.split('\n').collect();
    // a trailing newline is not a line
    let lines = if lines.last() == Some(&"") {
        &lines[..lines.len() - 1]
    } else {
        &lines[..]
    };
    if lines.len() <= limit {
        return content.to_string();
    }
    format!(
        "{}\n... ({} remaining lines)",
        lines[..limit].join("\n"),
        lines.len() - limit
    )
}

/// What is wrong with an llms.txt, as `llmstxt validate` judges it: one H1 at the top, a
/// blockquote summary, three links or more, no watermark characters.
pub fn llms_structure_issues(text: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let h1s = text.lines().filter(|l| l.starts_with("# ")).count();
    if !text.starts_with("# ") {
        issues.push("no H1 at the top".to_string());
    }
    if h1s > 1 {
        issues.push("more than one H1".to_string());
    }
    if !text.lines().any(|l| l.starts_with('>')) {
        issues.push("no blockquote summary".to_string());
    }
    let links = text
        .lines()
        .filter(|l| l.starts_with("- [") && l.contains("]("))
        .count();
    if links < 3 {
        issues.push(format!("only {links} links (fewer than 3)"));
    }
    if text.contains('\u{200b}') || text.contains('\u{feff}') {
        issues.push("watermark characters".to_string());
    }
    issues
}

/// The facts the builders read, taken from one audit: the crawl and the report.
#[derive(Debug, Clone)]
pub struct View<'a> {
    /// `scheme://host[:port]` of the start URL.
    pub root: String,
    pub home: Option<&'a CrawledPage>,
    pub findings: &'a [Finding],
    /// robots.txt as the probe fetched it: `None` when it was unreachable or absent.
    pub robots: Option<&'a str>,
    /// llms.txt as the probe fetched it: `None` when absent.
    pub llms: Option<&'a str>,
    /// The URLs the declared sitemap lists, in its order.
    pub sitemap_locs: Vec<String>,
    /// True when the audit could not read the site (refused address, unreachable): no fixes.
    pub refused: bool,
}

impl<'a> View<'a> {
    pub fn new(inputs: &'a SiteInputs, report: &'a SiteReport) -> View<'a> {
        let (scheme, rest) = inputs
            .start_url
            .split_once("://")
            .unwrap_or(("", &inputs.start_url));
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let robots = inputs
            .probes
            .robots
            .as_ref()
            .filter(|p| p.status == 200)
            .map(|p| p.body.as_str());
        let llms = inputs
            .probes
            .llms_txt
            .as_ref()
            .filter(|p| p.status == 200)
            .map(|p| p.body.as_str());
        let sitemap_locs = inputs
            .probes
            .sitemaps
            .documents
            .iter()
            .filter(|d| d.parse_ok && !d.is_index)
            .flat_map(|d| d.entries.iter().map(|e| e.loc.clone()))
            .collect();
        View {
            root: format!("{scheme}://{authority}"),
            home: inputs.pages.first(),
            findings: &report.findings,
            robots,
            llms,
            sitemap_locs,
            refused: report.findings.iter().any(|f| {
                matches!(
                    f.code,
                    "CRAWL_SITE_UNREACHABLE" | "CRAWL_SITE_REFUSED_ADDRESS"
                )
            }),
        }
    }

    fn has(&self, code: &str) -> bool {
        self.findings.iter().any(|f| f.code == code)
    }

    /// The findings of the home page with a code that starts with `prefix`.
    fn home_findings(&self, prefix: &str) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|f| f.code.starts_with(prefix))
            .filter(|f| match (&f.url, self.home) {
                (Some(url), Some(home)) => {
                    url == &home.url || home.final_url.as_deref() == Some(url.as_str())
                }
                (Some(_), None) => true,
                (None, _) => true,
            })
            .collect()
    }
}

/// The search and answer crawlers a robots.txt must leave allowed for the site to stay
/// searchable and quotable: the three answer bots and the two reference search crawlers.
pub const REFERENCE_BOTS: &[&str] = &[
    "OAI-SearchBot",
    "Claude-SearchBot",
    "PerplexityBot",
    "Googlebot",
    "Applebot",
];

/// The training crawlers of the roster: allowing them is an authorization decision, never a
/// search-visibility matter, so blocking them generates no fix.
pub const TRAINING_BOTS: &[&str] = &[
    "GPTBot",
    "ClaudeBot",
    "Google-Extended",
    "CCBot",
    "Applebot-Extended",
];

fn bot_block(bot: &str, note: &str) -> String {
    format!("# {bot}: {note}\nUser-agent: {bot}\nAllow: /\n")
}

/// The search and answer crawlers robots.txt blocks from the site root.
pub fn blocked_reference_bots(robots: &str) -> Vec<&'static str> {
    REFERENCE_BOTS
        .iter()
        .copied()
        .filter(|bot| !Robots::parse_for(robots, bot).allows("/"))
        .collect()
}

fn build_robots_fix(view: &View<'_>) -> Option<FixItem> {
    match view.robots {
        None => {
            let mut content = format!(
                "# robots.txt, full template (generated by the fix plan: the audit could not read /robots.txt, so it is treated as missing).\n\
                 # One three-line block per crawler: a comment, the User-agent line, an Allow line.\n\
                 # The search and answer crawlers below need their own rules to stay visible and quotable.\n\
                 # The training crawlers are an authorization decision: delete that group to opt out of training,\n\
                 # which does not affect search visibility.\n\
                 Sitemap: {}/sitemap.xml\n\n",
                view.root
            );
            for bot in REFERENCE_BOTS {
                content.push_str(&bot_block(bot, "search or answer crawler; keep allowed"));
            }
            content.push('\n');
            for bot in TRAINING_BOTS {
                content.push_str(&bot_block(
                    bot,
                    "training crawler; an authorization decision",
                ));
            }
            Some(
                FixItem::new(
                    Category::Robots,
                    format!(
                        "robots.txt missing: a full template for {} crawlers ({} with their own rules)",
                        REFERENCE_BOTS.len() + TRAINING_BOTS.len(),
                        REFERENCE_BOTS.len()
                    ),
                    content,
                    "robots.txt",
                    Action::Create,
                )
                .expect("bare file name"),
            )
        }
        Some(body) => {
            let blocked = blocked_reference_bots(body);
            if blocked.is_empty() {
                return None;
            }
            let mut content = String::from(
                "# Append to the end of the existing robots.txt (generated by the fix plan; a person reviews it before deployment).\n\
                 # Where an Allow and a Disallow are equally long the Allow wins, so appending Allow: / turns an\n\
                 # existing Disallow: / for that crawler around.\n\n",
            );
            for bot in &blocked {
                content.push_str(&bot_block(bot, "search or answer crawler; keep allowed"));
            }
            let head = blocked.join(", ");
            Some(
                FixItem::new(
                    Category::Robots,
                    format!(
                        "{} search or answer crawler(s) not allowed at the root ({head}): an Allow block to append",
                        blocked.len()
                    ),
                    content,
                    "robots-append.txt",
                    Action::Append,
                )
                .expect("bare file name"),
            )
        }
    }
}

fn build_llms_fix(view: &View<'_>) -> Option<FixItem> {
    let (exists, issues) = match view.llms {
        None => (false, Vec::new()),
        Some(text) => (true, llms_structure_issues(text)),
    };
    if exists && issues.is_empty() {
        return None;
    }
    let (title, desc) = view
        .home
        .map(|h| {
            (
                h.analysis.title.trim().to_string(),
                h.analysis.meta_description.trim().to_string(),
            )
        })
        .unwrap_or_default();
    let why = if !exists {
        "/llms.txt is missing".to_string()
    } else {
        format!("llms.txt is malformed ({})", issues.join("; "))
    };
    let title = if title.is_empty() {
        "YOUR_SITE_NAME".to_string()
    } else {
        title
    };
    let desc = if desc.is_empty() {
        "YOUR_SITE_DESCRIPTION".to_string()
    } else {
        desc
    };
    let mut l = vec![
        format!("# {title}"),
        String::new(),
        format!("> {desc}"),
        String::new(),
        "## Pages".to_string(),
        String::new(),
    ];
    let note = if view.sitemap_locs.is_empty() {
        for i in 1..=3 {
            l.push(format!(
                "- [YOUR_PAGE_NAME_{i}]({}/YOUR_PAGE_PATH_{i}): YOUR_PAGE_DESCRIPTION",
                view.root
            ));
        }
        "3 placeholders (the audit saw no sitemap URL)".to_string()
    } else {
        for loc in view.sitemap_locs.iter().take(50) {
            let name = loc
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(loc);
            l.push(format!("- [{name}]({loc}): YOUR_PAGE_DESCRIPTION"));
        }
        format!("{} URLs from the sitemap", view.sitemap_locs.len().min(50))
    };
    l.push(String::new());
    l.push(format!(
        "<!-- Skeleton generated by the fix plan ({note}): fill in the text after each colon before it goes live, and validate it -->"
    ));
    l.push(String::new());
    Some(
        FixItem::new(
            Category::Llms,
            format!("{why}: an llms.txt skeleton (H1, blockquote summary, ## Pages)"),
            l.join("\n"),
            "llms.txt",
            Action::Create,
        )
        .expect("bare file name"),
    )
}

const SCHEMA_FAQ_NOTE: &str = "FAQPage is not generated: Google shows FAQ rich results to almost no site any more (the source suite's deprecated-signals list); real question-and-answer content uses QAPage";

fn jsonld_block(value: &serde_json::Value) -> String {
    format!(
        "<script type=\"application/ld+json\">\n{}\n</script>",
        serde_json::to_string_pretty(value).unwrap_or_default()
    )
}

fn build_schema_fix(view: &View<'_>) -> Option<FixItem> {
    let has_jsonld = view.home.is_some_and(|h| !h.analysis.json_ld.is_empty());
    let missing_reported =
        view.has("SCHEMA_WEBSITE_MISSING") || view.has("SCHEMA_ORGANIZATION_MISSING");
    if has_jsonld && !missing_reported {
        // JSON-LD exists and the audit did not report a missing base entity: nothing to add.
        return None;
    }
    let name = view
        .home
        .map(|h| h.analysis.title.trim())
        .filter(|t| !t.is_empty())
        .unwrap_or("YOUR_ORG_NAME");
    let root = &view.root;
    let website = serde_json::json!({
        "@context": "https://schema.org", "@type": "WebSite", "name": name, "url": root,
    });
    let org = serde_json::json!({
        "@context": "https://schema.org", "@type": "Organization", "name": name, "url": root,
        "logo": format!("{root}/YOUR_LOGO_URL"), "sameAs": ["https://YOUR_SOCIAL_PROFILE"],
    });
    let content = format!(
        "<!-- JSON-LD snippet: paste into the <head> of every page (the audit: no JSON-LD, or the base entities missing). WebSite and Organization only; {SCHEMA_FAQ_NOTE} -->\n{}\n{}\n",
        jsonld_block(&website),
        jsonld_block(&org)
    );
    Some(
        FixItem::new(
            Category::Schema,
            "no JSON-LD, or the base entities missing: a WebSite and Organization snippet (FAQPage is not generated)".to_string(),
            content,
            "schema-jsonld.html",
            Action::Snippet,
        )
        .expect("bare file name"),
    )
}

/// Escape text for an HTML attribute or element, as the snippet's values are.
pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The meta tags the home page lacks, as (tag name, the line to add).
fn missing_meta(view: &View<'_>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(home) = view.home else {
        return out;
    };
    let a = &home.analysis;
    let title = a.title.trim();
    let desc = a.meta_description.trim();
    let og = |k: &str| {
        a.og.get(k)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    if view
        .home_findings("MISSING_TITLE")
        .iter()
        .any(|f| f.code == "MISSING_TITLE")
    {
        out.push((
            "title".into(),
            format!(
                "<title>{}</title>",
                escape(if title.is_empty() {
                    "YOUR_TITLE"
                } else {
                    title
                })
            ),
        ));
    }
    if view.has("MISSING_DESC") {
        out.push((
            "description".into(),
            format!(
                "<meta name=\"description\" content=\"{}\">",
                escape(if desc.is_empty() {
                    "YOUR_DESCRIPTION"
                } else {
                    desc
                })
            ),
        ));
    }
    if view.has("NO_CANONICAL") {
        let href = a
            .canonical
            .as_deref()
            .filter(|c| !c.is_empty())
            .or(home.final_url.as_deref())
            .unwrap_or(&home.url);
        out.push((
            "canonical".into(),
            format!("<link rel=\"canonical\" href=\"{}\">", escape(href)),
        ));
    }
    if view.has("OG_TITLE_MISSING") {
        out.push((
            "og:title".into(),
            format!(
                "<meta property=\"og:title\" content=\"{}\">",
                escape(og("og:title").unwrap_or(if title.is_empty() {
                    "YOUR_TITLE"
                } else {
                    title
                }))
            ),
        ));
    }
    if view.has("OG_DESCRIPTION_MISSING") {
        out.push((
            "og:description".into(),
            format!(
                "<meta property=\"og:description\" content=\"{}\">",
                escape(og("og:description").unwrap_or(if desc.is_empty() {
                    "YOUR_DESCRIPTION"
                } else {
                    desc
                }))
            ),
        ));
    }
    if view.has("OG_IMAGE_MISSING") {
        let image = og("og:image")
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}/YOUR_OG_IMAGE.png", view.root));
        out.push((
            "og:image".into(),
            format!(
                "<meta property=\"og:image\" content=\"{}\">",
                escape(&image)
            ),
        ));
    }
    out
}

fn build_meta_fix(view: &View<'_>) -> Option<FixItem> {
    let missing = missing_meta(view);
    if missing.is_empty() {
        return None;
    }
    let names: Vec<String> = missing.iter().map(|(n, _)| n.clone()).collect();
    let mut l = vec![format!(
        "<!-- Meta completion snippet: only the {} missing tag(s) ({}); values are the page's own or YOUR_* placeholders, escaped -->",
        names.len(),
        names.join(", ")
    )];
    l.extend(missing.into_iter().map(|(_, line)| line));
    l.push(String::new());
    Some(
        FixItem::new(
            Category::Meta,
            format!(
                "{} meta tag(s) missing ({}): a completion snippet",
                names.len(),
                names.join(", ")
            ),
            l.join("\n"),
            "meta-tags.html",
            Action::Snippet,
        )
        .expect("bare file name"),
    )
}

fn build_ai_discovery_fix(view: &View<'_>) -> Option<FixItem> {
    let (title, desc) = view
        .home
        .map(|h| {
            (
                h.analysis.title.trim().to_string(),
                h.analysis.meta_description.trim().to_string(),
            )
        })
        .unwrap_or_default();
    let payload = serde_json::json!({
        "_note": format!("experimental AI discovery endpoint skeleton, not a recognised standard; a person decides whether it is deployed at {}/ai/summary.json", view.root),
        "site_name": if title.is_empty() { "YOUR_SITE_NAME".to_string() } else { title },
        "description": if desc.is_empty() { "YOUR_SITE_DESCRIPTION".to_string() } else { desc },
        "canonical": view.root,
        "language": "YOUR_LANG (for example en, zh, ja)",
        "topics": ["YOUR_TOPIC_1", "YOUR_TOPIC_2"],
        "key_pages": [{"title": "YOUR_PAGE_NAME", "url": format!("{}/YOUR_PAGE_PATH", view.root),
                       "summary": "YOUR_PAGE_SUMMARY (one sentence, written to be quoted verbatim)"}],
    });
    Some(
        FixItem::new(
            Category::AiDiscovery,
            "optional category (off by default; --only ai_discovery turns it on): an ai/summary.json skeleton".to_string(),
            format!("{}\n", serde_json::to_string_pretty(&payload).unwrap_or_default()),
            "ai-summary.json",
            Action::Create,
        )
        .expect("bare file name"),
    )
}

fn build_content_fix(view: &View<'_>) -> Option<FixItem> {
    let weak: Vec<&Finding> = view
        .home_findings("CONTENT_")
        .into_iter()
        .filter(|f| f.penalized && f.code != "CONTENT_CORE_EEAT_SCORE")
        .collect();
    if weak.is_empty() {
        return None;
    }
    let title = view
        .home
        .map(|h| h.analysis.title.trim())
        .filter(|t| !t.is_empty())
        .unwrap_or("YOUR_PAGE_TITLE");
    let words = view.home.map(|h| h.analysis.word_count);
    let reasons: Vec<String> = weak
        .iter()
        .map(|f| {
            format!(
                "[{}] {}: {}",
                crate::seo_report::health::severity_name(f.severity),
                f.code,
                f.message
            )
        })
        .collect();
    let mut l = vec![
        format!("# Content rewrite outline: {title}"),
        String::new(),
        "> The fix plan writes an outline, never a rewrite: a person expands or rewrites the page, then the audit is run again to verify.".to_string(),
        String::new(),
        "## What the audit found (weak content signals)".to_string(),
        String::new(),
    ];
    l.extend(reasons.iter().map(|r| format!("- {r}")));
    l.push(String::new());
    l.push("## Rewrite targets".to_string());
    l.push(String::new());
    l.push(match words {
        Some(n) => format!("- Word count: {n} now (under 200 is thin, expand; over 15,000 is too long for one page, split it)"),
        None => "- Word count: under 200 is thin, over 15,000 is too long for one page".to_string(),
    });
    l.push("- Answer first (BLUF): the direct answer and its facts within the first 100 words, which answer engines quote most".to_string());
    l.push(
        "- Chunks: every section understandable on its own; one H1; two H2s or more".to_string(),
    );
    l.push(String::new());
    l.push("## Suggested structure (skeleton)".to_string());
    l.push(String::new());
    l.push("## <the direct answer: one sentence of core fact, and when it applies>".to_string());
    l.push(String::new());
    l.push("## <the expansion: mechanism, steps, data>".to_string());
    l.push(String::new());
    l.push("## <common questions> (real questions and answers use QAPage; FAQPage rich results are withdrawn)".to_string());
    l.push(String::new());
    l.push("## Completion checklist".to_string());
    l.push(String::new());
    l.push("- [ ] the direct answer is within the first 100 words".to_string());
    l.push("- [ ] one H1, two H2s or more, paragraphs of 50 to 200 characters".to_string());
    l.push("- [ ] the audit is run again and the word count and the lead passage pass".to_string());
    l.push(String::new());
    Some(
        FixItem::new(
            Category::Content,
            format!(
                "weak content signals ({} findings): a content-rewrite.md outline",
                reasons.len()
            ),
            l.join("\n"),
            "content-rewrite.md",
            Action::Create,
        )
        .expect("bare file name"),
    )
}

/// The artefacts of the selected categories, in the source's order; a category whose trigger
/// did not fire gives nothing. A refused audit (the site could not be read) gives nothing at all.
pub fn build(view: &View<'_>, only: &[Category]) -> Vec<FixItem> {
    if view.refused {
        return Vec::new();
    }
    Category::ALL
        .iter()
        .copied()
        .filter(|c| only.contains(c))
        .filter_map(|c| match c {
            Category::Robots => build_robots_fix(view),
            Category::Llms => build_llms_fix(view),
            Category::Schema => build_schema_fix(view),
            Category::Meta => build_meta_fix(view),
            Category::AiDiscovery => build_ai_discovery_fix(view),
            Category::Content => build_content_fix(view),
        })
        .collect()
}

/// Write the artefacts under `dir`, each under its bare file name and nowhere else. The
/// directory is created when it does not exist.
pub fn apply(fixes: &[FixItem], dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut written = Vec::new();
    for fx in fixes {
        let path = dir.join(&fx.file_name);
        std::fs::write(&path, &fx.content)?;
        written.push(path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo::SignalSeverity;
    use crate::seo_probe::sitemap::{SitemapDoc, SitemapEntryFact, SitemapFacts};
    use crate::seo_rules::Probes;

    fn home(url: &str, html: &str) -> CrawledPage {
        CrawledPage {
            url: url.to_string(),
            status: 200,
            html: html.to_string(),
            analysis: crate::seo::analyze(url, url, "", html),
            ..Default::default()
        }
    }

    fn probe(url: &str, status: u16, body: &str) -> crate::seo_rules::Probe {
        crate::seo_rules::Probe {
            url: url.to_string(),
            status,
            headers: Vec::new(),
            body: body.to_string(),
        }
    }

    fn inputs(
        pages: Vec<CrawledPage>,
        robots: Option<(&str, &str)>,
        llms: Option<(&str, &str)>,
        locs: &[&str],
    ) -> SiteInputs {
        let doc = SitemapDoc {
            url: "https://ex.test/sitemap.xml".into(),
            status: 200,
            parse_ok: true,
            entries: locs
                .iter()
                .map(|l| SitemapEntryFact {
                    loc: l.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        SiteInputs {
            start_url: "https://ex.test/".into(),
            pages,
            probes: Probes {
                robots: robots.map(|(u, b)| probe(u, 200, b)),
                llms_txt: llms.map(|(u, b)| probe(u, 200, b)),
                sitemaps: SitemapFacts {
                    documents: vec![doc],
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn report(
        findings: Vec<(
            &'static str,
            &'static str,
            SignalSeverity,
            Option<&'static str>,
        )>,
    ) -> SiteReport {
        SiteReport {
            score: 90,
            category_scores: Default::default(),
            bucket_scores: Default::default(),
            pages: Vec::new(),
            findings: findings
                .into_iter()
                .map(|(code, message, severity, url)| Finding {
                    category: crate::seo_report::catalogue::entries()
                        .iter()
                        .find(|e| e.code == code)
                        .map_or("content", |e| e.category),
                    code,
                    severity,
                    message: message.to_string(),
                    url: url.map(str::to_string),
                    penalized: true,
                    also: Vec::new(),
                })
                .collect(),
            categories: Default::default(),
        }
    }

    const RICH: &str = "<html lang=\"en\"><head><title>Harbor Garden Guides</title><meta name=\"description\" content=\"Practical guides for home gardeners.\"><link rel=\"canonical\" href=\"https://ex.test/\"><meta property=\"og:title\" content=\"Harbor Garden Guides\"><meta property=\"og:description\" content=\"Practical guides.\"><meta property=\"og:image\" content=\"https://ex.test/og.png\"><script type=\"application/ld+json\">{\"@context\":\"https://schema.org\",\"@type\":\"WebSite\",\"name\":\"Harbor\",\"url\":\"https://ex.test/\"}</script></head><body><h1>Guides</h1><p>Text.</p></body></html>";
    const GOOD_ROBOTS: &str = "User-agent: *\nAllow: /\nSitemap: https://ex.test/sitemap.xml\n";
    const GOOD_LLMS: &str = "# Harbor Garden Guides\n\n> Practical guides for home gardeners.\n\n## Pages\n\n- [Raised beds](https://ex.test/raised-beds): How to build\n- [Compost](https://ex.test/compost): How to compost\n- [Pollinators](https://ex.test/pollinators): Which plants\n";

    // ── `test_good_site_generates_nothing` ────────────────────────────────────────────────

    #[test]
    fn a_good_site_generates_nothing() {
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let rep = report(vec![]);
        let view = View::new(&inp, &rep);
        assert!(
            build(&view, Category::DEFAULT_ON).is_empty(),
            "{:?}",
            build(&view, Category::DEFAULT_ON)
        );
        // the optional category is generated only when asked for
        assert!(build(&view, &[Category::AiDiscovery]).len() == 1);
    }

    // ── `test_broken_site_generates_five_default_categories` ──────────────────────────────

    #[test]
    fn a_broken_site_generates_the_five_default_categories() {
        let inp = inputs(
            vec![home(
                "https://ex.test/",
                "<html><head></head><body><p>Short.</p></body></html>",
            )],
            None,
            None,
            &[],
        );
        let rep = report(vec![
            (
                "MISSING_TITLE",
                "the page has no title",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "MISSING_DESC",
                "the page has no meta description",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "NO_CANONICAL",
                "no canonical",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_TITLE_MISSING",
                "no og:title",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_DESCRIPTION_MISSING",
                "no og:description",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_IMAGE_MISSING",
                "no og:image",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "SCHEMA_WEBSITE_MISSING",
                "no WebSite entity",
                SignalSeverity::Warn,
                None,
            ),
            (
                "CONTENT_WORD_COUNT",
                "the page has 1 word; 300 expected",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
        ]);
        let fixes = build(&View::new(&inp, &rep), Category::DEFAULT_ON);
        let categories: Vec<Category> = fixes.iter().map(|f| f.category).collect();
        assert_eq!(categories, Category::DEFAULT_ON);
        for f in &fixes {
            assert_eq!(Path::new(&f.file_name).components().count(), 1);
            assert!(!f.content.is_empty());
            assert!(!f.description.is_empty());
        }
    }

    // ── `test_robots_missing_creates_full_bot_template`, `test_robots_blocked_bot_append_and_allowed_none` ──

    #[test]
    fn a_missing_robots_txt_gets_the_full_template_and_a_blocked_answer_bot_an_append() {
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            None,
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let rep = report(vec![]);
        let view = View::new(&inp, &rep);
        let fixes = build(&view, &[Category::Robots]);
        assert_eq!(fixes.len(), 1);
        let fx = &fixes[0];
        assert_eq!(
            (fx.action.name(), fx.file_name.as_str()),
            ("create", "robots.txt")
        );
        assert!(fx.content.contains("Sitemap: https://ex.test/sitemap.xml"));
        for bot in REFERENCE_BOTS.iter().chain(TRAINING_BOTS) {
            assert!(
                fx.content
                    .contains(&format!("User-agent: {bot}\nAllow: /\n")),
                "{bot}"
            );
        }
        assert!(
            fx.description.contains("10 crawlers")
                && fx.description.contains("5 with their own rules"),
            "{}",
            fx.description
        );
        // a blocked answer bot: an append block naming it; allowed: nothing; a blocked training crawler: nothing
        let blocked = "User-agent: OAI-SearchBot\nDisallow: /\n\nUser-agent: GPTBot\nDisallow: /\n\nUser-agent: *\nAllow: /\n";
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", blocked)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let rep = report(vec![]);
        let view = View::new(&inp, &rep);
        assert_eq!(blocked_reference_bots(blocked), vec!["OAI-SearchBot"]);
        let fixes = build(&view, &[Category::Robots]);
        assert_eq!(fixes.len(), 1);
        assert_eq!(
            (fixes[0].action.name(), fixes[0].file_name.as_str()),
            ("append", "robots-append.txt")
        );
        assert!(fixes[0]
            .content
            .contains("User-agent: OAI-SearchBot\nAllow: /"));
        assert!(
            !fixes[0].content.contains("User-agent: GPTBot"),
            "a training block is a decision, not a fix"
        );
        assert!(fixes[0].description.contains("OAI-SearchBot"));
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some((
                "https://ex.test/robots.txt",
                "User-agent: GPTBot\nDisallow: /\n\nUser-agent: *\nAllow: /\n",
            )),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        assert!(build(&View::new(&inp, &report(vec![])), &[Category::Robots]).is_empty());
        // a wildcard disallow blocks every reference bot
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", "User-agent: *\nDisallow: /\n")),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let fx = &build(&View::new(&inp, &report(vec![])), &[Category::Robots])[0];
        assert_eq!(
            blocked_reference_bots("User-agent: *\nDisallow: /\n").len(),
            5
        );
        assert!(fx.content.contains("User-agent: Applebot\nAllow: /"));
    }

    // ── `test_llms_missing_malformed_valid` ───────────────────────────────────────────────

    #[test]
    fn llms_is_generated_when_missing_or_malformed_and_not_when_valid() {
        let locs = [
            "https://ex.test/raised-beds",
            "https://ex.test/compost",
            "https://ex.test/pollinators",
        ];
        // missing
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            None,
            &locs,
        );
        let fx = &build(&View::new(&inp, &report(vec![])), &[Category::Llms])[0];
        assert_eq!(
            (fx.action.name(), fx.file_name.as_str()),
            ("create", "llms.txt")
        );
        assert!(fx.description.contains("/llms.txt is missing"));
        assert!(fx.content.starts_with(
            "# Harbor Garden Guides\n\n> Practical guides for home gardeners.\n\n## Pages\n"
        ));
        assert!(fx
            .content
            .contains("- [raised-beds](https://ex.test/raised-beds): YOUR_PAGE_DESCRIPTION"));
        assert!(fx.content.contains("3 URLs from the sitemap"));
        assert!(
            llms_structure_issues(&fx.content).is_empty(),
            "the skeleton is valid as generated"
        );
        // malformed
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", "just some text")),
            &locs,
        );
        let fx = &build(&View::new(&inp, &report(vec![])), &[Category::Llms])[0];
        assert!(
            fx.description.contains(
                "malformed (no H1 at the top; no blockquote summary; only 0 links (fewer than 3))"
            ),
            "{}",
            fx.description
        );
        // valid: nothing
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &locs,
        );
        assert!(build(&View::new(&inp, &report(vec![])), &[Category::Llms]).is_empty());
        // no sitemap URLs: three placeholders
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            None,
            &[],
        );
        let fx = &build(&View::new(&inp, &report(vec![])), &[Category::Llms])[0];
        assert!(fx.content.contains(
            "- [YOUR_PAGE_NAME_1](https://ex.test/YOUR_PAGE_PATH_1): YOUR_PAGE_DESCRIPTION"
        ));
        // the structure check itself
        assert_eq!(
            llms_structure_issues("# A\n\n> b\n\n- [x](u)\n- [y](v)\n"),
            vec!["only 2 links (fewer than 3)".to_string()]
        );
        assert!(llms_structure_issues("t # a\n").contains(&"no H1 at the top".to_string()));
        assert!(
            llms_structure_issues("# a\n# b\n> c\n- [x](u)\n- [y](v)\n- [z](w)\n")
                .contains(&"more than one H1".to_string())
        );
        assert!(
            llms_structure_issues("# a\n> c\u{200b}\n- [x](u)\n- [y](v)\n- [z](w)\n")
                .contains(&"watermark characters".to_string())
        );
    }

    // ── `test_schema_webiste_org_and_no_faqpage` ──────────────────────────────────────────

    #[test]
    fn the_schema_snippet_has_website_and_organization_and_no_faqpage() {
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        // JSON-LD present and nothing reported missing: nothing
        assert!(build(&View::new(&inp, &report(vec![])), &[Category::Schema]).is_empty());
        // the base entity reported missing: a snippet
        let rep = report(vec![(
            "SCHEMA_ORGANIZATION_MISSING",
            "no Organization entity",
            SignalSeverity::Warn,
            None,
        )]);
        let fx = &build(&View::new(&inp, &rep), &[Category::Schema])[0];
        assert_eq!(
            (fx.action.name(), fx.file_name.as_str()),
            ("snippet", "schema-jsonld.html")
        );
        assert!(
            fx.content.contains("\"@type\": \"WebSite\"")
                && fx.content.contains("\"@type\": \"Organization\"")
        );
        assert!(
            fx.content.contains("\"name\": \"Harbor Garden Guides\"")
                && fx.content.contains("\"url\": \"https://ex.test\"")
        );
        assert!(
            fx.content
                .contains("\"logo\": \"https://ex.test/YOUR_LOGO_URL\"")
                && fx.content.contains("https://YOUR_SOCIAL_PROFILE")
        );
        assert!(!fx.content.contains("\"FAQPage\""));
        assert!(fx.content.contains("FAQPage is not generated"));
        // no JSON-LD at all: a snippet with the placeholder name
        let inp = inputs(
            vec![home(
                "https://ex.test/",
                "<html><head></head><body><p>x</p></body></html>",
            )],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let fx = &build(&View::new(&inp, &report(vec![])), &[Category::Schema])[0];
        assert!(fx.content.contains("\"name\": \"YOUR_ORG_NAME\""));
    }

    // ── `test_meta_placeholders_for_all_missing`, `test_meta_existing_values_html_escaped` ──

    #[test]
    fn meta_placeholders_when_everything_is_missing_and_existing_values_are_escaped() {
        let inp = inputs(
            vec![home(
                "https://ex.test/",
                "<html><head></head><body><p>x</p></body></html>",
            )],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let rep = report(vec![
            (
                "MISSING_TITLE",
                "no title",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "MISSING_DESC",
                "no description",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "NO_CANONICAL",
                "no canonical",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_TITLE_MISSING",
                "no og:title",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_DESCRIPTION_MISSING",
                "no og:description",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_IMAGE_MISSING",
                "no og:image",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
        ]);
        let fx = &build(&View::new(&inp, &rep), &[Category::Meta])[0];
        assert_eq!(
            (fx.action.name(), fx.file_name.as_str()),
            ("snippet", "meta-tags.html")
        );
        assert_eq!(fx.description, "6 meta tag(s) missing (title, description, canonical, og:title, og:description, og:image): a completion snippet");
        for line in [
            "<title>YOUR_TITLE</title>",
            "<meta name=\"description\" content=\"YOUR_DESCRIPTION\">",
            "<link rel=\"canonical\" href=\"https://ex.test/\">",
            "<meta property=\"og:title\" content=\"YOUR_TITLE\">",
            "<meta property=\"og:description\" content=\"YOUR_DESCRIPTION\">",
            "<meta property=\"og:image\" content=\"https://ex.test/YOUR_OG_IMAGE.png\">",
        ] {
            assert!(fx.content.contains(line), "{line}\n{}", fx.content);
        }
        // only the missing tags, with the page's own values, escaped
        let html = "<html><head><title>Herbs &amp; Spices \"101\"</title><meta name=\"description\" content=\"Grow <everything>\"></head><body><p>x</p></body></html>";
        let inp = inputs(
            vec![home("https://ex.test/", html)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let rep = report(vec![
            (
                "NO_CANONICAL",
                "no canonical",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_TITLE_MISSING",
                "no og:title",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
            (
                "OG_DESCRIPTION_MISSING",
                "no og:description",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
        ]);
        let fx = &build(&View::new(&inp, &rep), &[Category::Meta])[0];
        let analysed = home("https://ex.test/", html).analysis;
        let title = escape(analysed.title.trim());
        let description = escape(analysed.meta_description.trim());
        assert!(
            fx.content
                .contains(&format!("<meta property=\"og:title\" content=\"{title}\">"))
                && fx.content.contains(&format!(
                    "<meta property=\"og:description\" content=\"{description}\">"
                )),
            "{} vs {}",
            title,
            fx.content
        );
        assert!(
            title.contains("&amp;") && title.contains("&quot;"),
            "escaped: {title}"
        );
        assert!(!fx.content.contains("<title>") && !fx.content.contains("name=\"description\""));
        // a canonical that redirects: the final address is the self-referencing default
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        assert!(build(&View::new(&inp, &report(vec![])), &[Category::Meta]).is_empty());
    }

    // ── `test_content_thin_vs_rich` ──────────────────────────────────────────────────────

    #[test]
    fn a_thin_home_page_gets_an_outline_and_a_rich_one_nothing() {
        let rep = report(vec![(
            "CONTENT_WORD_COUNT",
            "the page has 1 word; 300 expected",
            SignalSeverity::Warn,
            Some("https://ex.test/"),
        )]);
        let inp = inputs(
            vec![home(
                "https://ex.test/",
                "<html><head><title>Thin</title></head><body><p>Short.</p></body></html>",
            )],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        let fx = &build(&View::new(&inp, &rep), &[Category::Content])[0];
        assert_eq!(
            (fx.action.name(), fx.file_name.as_str()),
            ("create", "content-rewrite.md")
        );
        assert!(fx.content.starts_with("# Content rewrite outline: Thin\n"));
        assert!(fx
            .content
            .contains("- [warn] CONTENT_WORD_COUNT: the page has 1 word; 300 expected"));
        let words = home(
            "https://ex.test/",
            "<html><head><title>Thin</title></head><body><p>Short.</p></body></html>",
        )
        .analysis
        .word_count;
        assert!(
            fx.content.contains(&format!("- Word count: {words} now")),
            "{}",
            fx.content
        );
        assert!(fx.content.contains("## Completion checklist"));
        // a content finding on another page is not the home page's
        let rep = report(vec![(
            "CONTENT_WORD_COUNT",
            "thin",
            SignalSeverity::Warn,
            Some("https://ex.test/other"),
        )]);
        assert!(build(&View::new(&inp, &rep), &[Category::Content]).is_empty());
        // the CORE-EEAT observation is an observation, not a weak signal
        let mut observation = report(vec![(
            "CONTENT_CORE_EEAT_SCORE",
            "CORE-EEAT subset: 55 of 100 (band C)",
            SignalSeverity::Pass,
            Some("https://ex.test/"),
        )]);
        observation.findings[0].penalized = false;
        let rep = observation;
        assert!(build(&View::new(&inp, &rep), &[Category::Content]).is_empty());
        // rich: nothing
        let inp = inputs(
            vec![home("https://ex.test/", RICH)],
            Some(("https://ex.test/robots.txt", GOOD_ROBOTS)),
            Some(("https://ex.test/llms.txt", GOOD_LLMS)),
            &[],
        );
        assert!(build(&View::new(&inp, &report(vec![])), &[Category::Content]).is_empty());
    }

    // ── `test_fixitem_shape_and_validation`, `test_preview_unit_truncation` ───────────────

    #[test]
    fn a_fix_item_takes_a_bare_file_name_only_and_the_preview_counts_the_rest() {
        assert!(FixItem::new(Category::Robots, "d", "c", "robots.txt", Action::Create).is_ok());
        for bad in [
            "../robots.txt",
            "seo-fixes/robots.txt",
            "dir/robots.txt",
            ".",
            "..",
            "",
            "a\\b",
        ] {
            assert!(
                FixItem::new(Category::Robots, "d", "c", bad, Action::Create).is_err(),
                "{bad:?}"
            );
        }
        assert_eq!(Category::parse("ai_discovery"), Some(Category::AiDiscovery));
        assert_eq!(Category::parse("robots "), Some(Category::Robots));
        assert_eq!(Category::parse("nope"), None);
        assert_eq!(preview("a\nb\n", 30), "a\nb\n");
        let long = (1..=40)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            preview(&long, 30),
            format!(
                "{}\n... (10 remaining lines)",
                (1..=30)
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        );
    }

    // ── `test_apply_writes_only_seo_fixes_dir`, `test_audit_refused_no_fixes_exit_2` ───────

    #[test]
    fn apply_writes_only_under_the_directory_and_a_refused_audit_generates_nothing() {
        let dir = std::env::temp_dir().join(format!("webfold-seo-fix-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inp = inputs(
            vec![home(
                "https://ex.test/",
                "<html><head></head><body><p>Short.</p></body></html>",
            )],
            None,
            None,
            &[],
        );
        let rep = report(vec![(
            "MISSING_TITLE",
            "no title",
            SignalSeverity::Warn,
            Some("https://ex.test/"),
        )]);
        let fixes = build(&View::new(&inp, &rep), Category::DEFAULT_ON);
        let written = apply(&fixes, &dir).expect("write");
        assert_eq!(written.len(), fixes.len());
        for (path, fx) in written.iter().zip(&fixes) {
            assert_eq!(path.parent(), Some(dir.as_path()));
            assert_eq!(
                path.file_name().and_then(|n| n.to_str()),
                Some(fx.file_name.as_str())
            );
            assert_eq!(std::fs::read_to_string(path).unwrap(), fx.content);
        }
        let _ = std::fs::remove_dir_all(&dir);
        // a refused audit: nothing is generated, whatever the findings say
        let rep = report(vec![
            (
                "CRAWL_SITE_REFUSED_ADDRESS",
                "refused",
                SignalSeverity::Fail,
                None,
            ),
            (
                "MISSING_TITLE",
                "no title",
                SignalSeverity::Warn,
                Some("https://ex.test/"),
            ),
        ]);
        let view = View::new(&inp, &rep);
        assert!(view.refused);
        assert!(build(&view, Category::ALL).is_empty());
    }
}
