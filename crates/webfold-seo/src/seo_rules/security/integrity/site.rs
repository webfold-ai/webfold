//! Site-wide integrity heuristics: comparisons across the crawl and the crawler user-agent
//! variants. Every finding is labelled as a heuristic and not penalised.

use super::*;
use crate::seo_rules::is_ok;

/// Outlier cut-off: a page whose own similarity to the rest is below this is a candidate.
const OUTLIER_OWN_MAX: f64 = 0.2;
/// The other pages must agree with each other at least this well for a page to stand out.
const OUTLIER_PEERS_MIN: f64 = 0.6;
/// Fewest pages (and non-empty sets) before a comparison means anything.
const MIN_COMPARED: usize = 4;
/// Most pages compared pairwise, to keep the cost bounded.
const MAX_COMPARED: usize = 120;
/// Words of body text per page used for near-duplicate detection.
const SHINGLE_WORDS: usize = 1_500;
/// Shingle width in words.
const SHINGLE: usize = 5;
/// Body similarity at which two pages count as near-duplicates.
const DOORWAY_SIMILARITY: f64 = 0.8;
/// Near-duplicate pages needed before a cluster is reported as doorway-like.
const DOORWAY_MIN_CLUSTER: usize = 10;
/// Distinct titles a near-duplicate cluster needs (identical titles are a different problem).
const DOORWAY_MIN_TITLES: usize = 5;
/// Word-count ratio below which the crawler view is reported as thin.
const CLOAK_RATIO: f64 = 0.5;
/// Words the richer view must have before the ratio counts.
const CLOAK_MIN_WORDS: usize = 200;

/// Chrome outliers: a page whose header, nav and footer markup shares little with the other
/// pages' chrome, while the other pages agree with each other.
pub(in crate::seo_rules::security) fn chrome_outlier_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let pages = compared_pages(inputs);
    let sets: Vec<BTreeSet<String>> = pages
        .iter()
        .map(|p| chrome_tokens(&p.html.to_ascii_lowercase()))
        .collect();
    outlier_findings(
        &pages,
        &sets,
        "INTEGRITY_CHROME_OUTLIER",
        "header, nav and footer markup",
    )
}

/// Template discontinuity: a page whose stylesheets and scripts none of the other pages load.
pub(in crate::seo_rules::security) fn template_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let pages = compared_pages(inputs);
    let sets: Vec<BTreeSet<String>> = pages
        .iter()
        .map(|p| {
            resources(&Doc::parse(&p.html))
                .into_iter()
                .filter(|r| r.kind != Kind::Other)
                .map(|r| resource_path(&r.url))
                .collect()
        })
        .collect();
    outlier_findings(
        &pages,
        &sets,
        "INTEGRITY_TEMPLATE_DISCONTINUITY",
        "stylesheet and script set",
    )
}

/// Cloaking heuristic: the Googlebot response differs from the desktop Chrome response in title,
/// or is much thinner in words.
pub(in crate::seo_rules::security) fn cloaking_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    let ok = |v: &&crate::seo_probe::net::UaVariantFact| {
        v.error.is_none() && (200..300).contains(&v.status)
    };
    let bot = inputs
        .probes
        .net
        .ua_variants
        .iter()
        .filter(ok)
        .find(|v| v.agent == "Googlebot");
    let human = inputs
        .probes
        .net
        .ua_variants
        .iter()
        .filter(ok)
        .find(|v| v.agent == "Desktop Chrome");
    let (Some(bot), Some(human)) = (bot, human) else {
        return out;
    };
    if bot.title != human.title {
        out.push(finding(
            "integrity",
            "INTEGRITY_CLOAKING",
            SignalSeverity::Warn,
            format!(
                "Heuristic: Googlebot receives title {:?} but desktop Chrome receives {:?}",
                short(&bot.title, 80),
                short(&human.title, 80)
            ),
            None,
            false,
        ));
    }
    let (thin, rich) = if bot.word_count < human.word_count {
        (bot, human)
    } else {
        (human, bot)
    };
    if rich.word_count >= CLOAK_MIN_WORDS
        && (thin.word_count as f64) < CLOAK_RATIO * rich.word_count as f64
    {
        out.push(finding(
            "integrity",
            "INTEGRITY_CLOAKING",
            SignalSeverity::Warn,
            format!(
                "Heuristic: the {} view has {} words, the {} view has {}",
                thin.agent, thin.word_count, rich.agent, rich.word_count
            ),
            None,
            false,
        ));
    }
    out
}

/// Doorway heuristic: a group of at least ten crawled pages whose body text is nearly identical
/// while their titles vary.
pub(in crate::seo_rules::security) fn doorway_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let pages = compared_pages(inputs);
    let shingles: Vec<BTreeSet<u64>> = pages
        .iter()
        .map(|p| shingle_set(&visible_text(&p.html)))
        .collect();
    let mut assigned = vec![false; pages.len()];
    let mut out = Vec::new();
    for i in 0..pages.len() {
        if assigned[i] || shingles[i].is_empty() {
            continue;
        }
        let mut cluster = vec![i];
        for j in (i + 1)..pages.len() {
            if !assigned[j]
                && !shingles[j].is_empty()
                && jaccard(&shingles[i], &shingles[j]) >= DOORWAY_SIMILARITY
            {
                cluster.push(j);
            }
        }
        if cluster.len() < DOORWAY_MIN_CLUSTER {
            continue;
        }
        let titles: BTreeSet<&str> = cluster
            .iter()
            .map(|&k| pages[k].analysis.title.as_str())
            .collect();
        if titles.len() < DOORWAY_MIN_TITLES {
            continue;
        }
        for &k in &cluster {
            assigned[k] = true;
        }
        let sample: Vec<String> = cluster
            .iter()
            .take(5)
            .map(|&k| pages[k].url.clone())
            .collect();
        out.push(finding(
            "integrity",
            "INTEGRITY_SEO_DOORWAY",
            SignalSeverity::Warn,
            format!(
                "Heuristic: {} pages share at least {:.0}% of their body text with {} distinct titles (e.g. {})",
                cluster.len(),
                DOORWAY_SIMILARITY * 100.0,
                titles.len(),
                list(&sample)
            ),
            None,
            false,
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Shared comparison machinery
// ---------------------------------------------------------------------------------------------

/// Successful HTML pages, bounded, in crawl order.
fn compared_pages(inputs: &SiteInputs) -> Vec<&CrawledPage> {
    inputs
        .pages
        .iter()
        .filter(|p| is_ok(p) && !p.html.is_empty())
        .take(MAX_COMPARED)
        .collect()
}

/// Pages whose set is an outlier against the rest: low similarity to every other page on
/// average, while the other pages agree with each other.
fn outlier_findings(
    pages: &[&CrawledPage],
    sets: &[BTreeSet<String>],
    code: &'static str,
    what: &str,
) -> Vec<Finding> {
    let n = sets.len();
    if n < MIN_COMPARED || sets.iter().filter(|s| !s.is_empty()).count() < MIN_COMPARED {
        return Vec::new();
    }
    let mut row = vec![0.0f64; n];
    let mut total = 0.0f64;
    for i in 0..n {
        for j in (i + 1)..n {
            let s = jaccard_strings(&sets[i], &sets[j]);
            row[i] += s;
            row[j] += s;
            total += s;
        }
    }
    let others_pairs = ((n - 1) * (n - 2)) as f64 / 2.0;
    let mut out = Vec::new();
    for i in 0..n {
        let own = row[i] / (n - 1) as f64;
        let peers = (total - row[i]) / others_pairs;
        if own < OUTLIER_OWN_MAX && peers >= OUTLIER_PEERS_MIN {
            out.push(finding(
                "integrity",
                code,
                SignalSeverity::Warn,
                format!(
                    "Heuristic: this page's {what} is similar to {:.0}% of the other {} crawled pages' on average; the others agree with each other ({:.0}%)",
                    own * 100.0,
                    n - 1,
                    peers * 100.0
                ),
                Some(pages[i].url.as_str()),
                false,
            ));
        }
    }
    out
}

/// Jaccard similarity of two string sets. Two empty sets are not similar.
fn jaccard_strings(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    a.intersection(b).count() as f64 / union as f64
}

/// Jaccard similarity of two shingle sets.
fn jaccard(a: &BTreeSet<u64>, b: &BTreeSet<u64>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    a.intersection(b).count() as f64 / union as f64
}

/// Header, nav and footer markup of a page, as tag names and class tokens (lowercase input).
fn chrome_tokens(lower: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for tag in ["header", "nav", "footer"] {
        let open = format!("<{tag}");
        let close = format!("</{tag}");
        let mut from = 0usize;
        let mut blocks = 0usize;
        while let Some(pos) = lower.get(from..).and_then(|s| s.find(&open)) {
            let start = from + pos;
            let end = lower
                .get(start..)
                .and_then(|s| s.find(&close))
                .map_or(lower.len(), |p| start + p);
            if let Some(block) = lower.get(start..end) {
                collect_tokens(block, &mut out);
            }
            from = end.max(start + open.len());
            blocks += 1;
            if blocks >= MAX_MATCHES || from >= lower.len() {
                break;
            }
        }
    }
    out
}

/// Tag names and class tokens of a markup fragment.
fn collect_tokens(fragment: &str, out: &mut BTreeSet<String>) {
    for tag in fragment.split('<').skip(1) {
        let name: String = tag
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if !name.is_empty() {
            out.insert(name);
        }
    }
    let mut rest = fragment;
    while let Some(pos) = rest.find("class=\"") {
        let after = &rest[pos + 7..];
        let Some(end) = after.find('"') else { break };
        for class in after[..end].split_whitespace() {
            out.insert(format!(".{class}"));
        }
        rest = &after[end..];
    }
}

/// Path of a subresource URL, without scheme, host, query or fragment.
fn resource_path(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = if url.starts_with("//") {
        url.trim_start_matches('/')
            .split_once('/')
            .map_or("/", |(_, p)| p)
    } else {
        rest.find('/').map_or("/", |i| &rest[i..])
    };
    format!(
        "/{}",
        path.trim_start_matches('/')
            .split(['?', '#'])
            .next()
            .unwrap_or("")
    )
}

/// Visible words of a page, lowercase: script and style bodies and tags removed.
pub(in crate::seo_rules::security) fn visible_text(html: &str) -> String {
    let mut s = html.to_ascii_lowercase();
    for (open, close) in [("<script", "</script>"), ("<style", "</style>")] {
        let mut guard = 0usize;
        while let Some(start) = s.find(open) {
            let end = s[start..]
                .find(close)
                .map_or(s.len(), |p| start + p + close.len());
            s.replace_range(start..end, " ");
            guard += 1;
            if guard >= MAX_MATCHES {
                break;
            }
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if in_tag => {}
            _ => out.push(c),
        }
    }
    out
}

/// Hashed word shingles of the first `SHINGLE_WORDS` words of a text.
fn shingle_set(text: &str) -> BTreeSet<u64> {
    use std::hash::{Hash, Hasher};
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(SHINGLE_WORDS)
        .collect();
    let mut out = BTreeSet::new();
    if words.len() < SHINGLE {
        return out;
    }
    for window in words.windows(SHINGLE) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        window.hash(&mut h);
        out.insert(h.finish());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::net::{NetFacts, UaVariantFact};
    use crate::seo_rules::Probes;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn pages(n: usize) -> Vec<CrawledPage> {
        (0..n)
            .map(|i| CrawledPage {
                url: format!("https://ex.test/p{i}"),
                status: 200,
                html: "<html></html>".into(),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn outlier_is_reported_when_peers_agree() {
        let ps = pages(5);
        let refs: Vec<&CrawledPage> = ps.iter().collect();
        let same = set(&["header", ".nav", "nav", "footer"]);
        let mut sets = vec![same.clone(); 4];
        sets.push(set(&["aside", ".spam"]));
        let f = outlier_findings(&refs, &sets, "INTEGRITY_CHROME_OUTLIER", "chrome");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].url.as_deref(), Some("https://ex.test/p4"));
        assert!(!f[0].penalized);
    }

    #[test]
    fn uniform_site_has_no_outlier() {
        let ps = pages(5);
        let refs: Vec<&CrawledPage> = ps.iter().collect();
        let sets = vec![set(&["header", "nav"]); 5];
        assert!(outlier_findings(&refs, &sets, "INTEGRITY_CHROME_OUTLIER", "chrome").is_empty());
    }

    #[test]
    fn too_few_pages_is_silent() {
        let ps = pages(3);
        let refs: Vec<&CrawledPage> = ps.iter().collect();
        let sets = vec![set(&["a"]), set(&["a"]), set(&["b"])];
        assert!(outlier_findings(&refs, &sets, "INTEGRITY_CHROME_OUTLIER", "chrome").is_empty());
    }

    #[test]
    fn chrome_tokens_read_header_nav_footer_only() {
        let html = r#"<body><header class="top bar"><nav><a class="link">x</a></nav></header><main class="inside"></main><footer>f</footer></body>"#;
        let t = chrome_tokens(&html.to_ascii_lowercase());
        assert!(t.contains("nav") && t.contains(".bar") && t.contains("footer"));
        assert!(!t.contains(".inside"));
    }

    fn ua(agent: &str, title: &str, words: usize) -> UaVariantFact {
        UaVariantFact {
            agent: agent.to_string(),
            status: 200,
            bytes: 0,
            title: title.to_string(),
            text_hash: String::new(),
            canonical: None,
            robots_meta: None,
            word_count: words,
            headers: Vec::new(),
            link_count: 0,
            error: None,
            ..Default::default()
        }
    }

    fn cloak(bot: UaVariantFact, human: UaVariantFact) -> Vec<Finding> {
        let inputs = SiteInputs {
            probes: Probes {
                net: NetFacts {
                    ua_variants: vec![bot, human],
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        cloaking_findings(&inputs)
    }

    #[test]
    fn cloaking_title_and_word_gap_are_heuristic_warnings() {
        let f = cloak(
            ua("Googlebot", "Cheap pills", 900),
            ua("Desktop Chrome", "Acme", 900),
        );
        assert_eq!(f.len(), 1);
        assert!(!f[0].penalized);
        let g = cloak(
            ua("Googlebot", "Acme", 40),
            ua("Desktop Chrome", "Acme", 900),
        );
        assert_eq!(g.len(), 1);
        assert!(g[0].message.contains("Googlebot"));
        assert!(cloak(
            ua("Googlebot", "Acme", 880),
            ua("Desktop Chrome", "Acme", 900)
        )
        .is_empty());
    }

    #[test]
    fn visible_text_drops_scripts_and_tags() {
        let t = visible_text("<p>Hello <b>world</b></p><script>var secret=1;</script>");
        assert!(t.contains("hello") && t.contains("world"));
        assert!(!t.contains("secret"));
    }

    #[test]
    fn doorway_cluster_of_templated_pages_is_reported() {
        let body = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega ";
        let mut ps = Vec::new();
        for i in 0..12 {
            ps.push(CrawledPage {
                url: format!("https://ex.test/city-{i}"),
                status: 200,
                html: format!("<html><body><p>{}</p></body></html>", body.repeat(8)),
                analysis: crate::seo::SeoAnalysis {
                    title: format!("Plumber in town {i}"),
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        let inputs = SiteInputs {
            pages: ps,
            ..Default::default()
        };
        let f = doorway_findings(&inputs);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "INTEGRITY_SEO_DOORWAY");
    }

    #[test]
    fn resource_path_drops_host_and_query() {
        assert_eq!(resource_path("https://cdn.test/a/app.js?v=2"), "/a/app.js");
        assert_eq!(resource_path("/site.css"), "/site.css");
        assert_eq!(resource_path("//cdn.test/x.css"), "/x.css");
    }
}
