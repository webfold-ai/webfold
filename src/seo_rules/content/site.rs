//! Site-wide content checks: duplicates, page-type norms, title templates, canonical loops and
//! drift, social profile presence, asset divergence, font sprawl, terminology and voice.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use super::html;
use super::{text, warn, Ctx, CONTENT, CORE, SOCIAL};
use crate::crawl_plan;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_rules::is_ok;

/// Most pages compared pairwise for near-duplicate content.
const NEAR_DUP_PAGES: usize = 500;
/// Largest simhash distance that counts as near-identical text.
const NEAR_DUP_BITS: u32 = 5;
/// Fewest words for a page's body to take part in duplicate detection.
const MIN_WORDS_EXACT: usize = 50;
const MIN_WORDS_NEAR: usize = 100;
/// Most findings listed for any one site-wide check.
const LIST_CAP: usize = 20;
const SEPARATORS: &[&str] = &["|", "»", "::", " - ", " – ", " — ", " · ", " > "];
const SOCIAL_PROFILE_HOSTS: &[&str] = &[
    "facebook.com",
    "twitter.com",
    "x.com",
    "instagram.com",
    "linkedin.com",
    "youtube.com",
    "tiktok.com",
    "pinterest.com",
];
const GENERIC_FONTS: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "inherit",
    "initial",
    "unset",
    "ui-sans-serif",
    "ui-serif",
    "ui-monospace",
    "-apple-system",
    "blinkmacsystemfont",
];

/// (concept, spellings, case-sensitive). Spellings are counted as whole words or phrases.
const CONCEPTS: &[(&str, &[&str], bool)] = &[
    (
        "sign in",
        &["sign in", "sign-in", "log in", "log-in", "login", "signin"],
        false,
    ),
    ("email", &["email", "e-mail"], false),
    (
        "sign up",
        &[
            "sign up",
            "sign-up",
            "signup",
            "register",
            "create account",
            "create an account",
            "create your account",
        ],
        false,
    ),
    ("FAQ", &["FAQ", "FAQs", "Faq"], true),
];

pub(super) fn run(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let ctxs: Vec<Ctx<'_>> = inputs
        .pages
        .iter()
        .enumerate()
        .map(|(i, p)| Ctx::new(inputs, p, i == 0))
        .collect();
    // On an indexable site, noindex pages sit outside the comparison. A noindex start page
    // means the whole host is out of search (a staging copy), so nothing is excluded.
    let start_noindex = ctxs.first().is_some_and(|c| c.noindex);
    let judged: Vec<&Ctx<'_>> = ctxs
        .iter()
        .filter(|c| is_ok(c.page) && !c.page.html.trim().is_empty())
        .filter(|c| start_noindex || !c.noindex)
        .collect();
    if judged.is_empty() {
        return;
    }
    duplicates(&judged, out);
    near_duplicates(&judged, out);
    thin_vs_norm(&judged, out);
    title_pattern(&judged, out);
    canonical_loops(&judged, out);
    canonical_drift(&judged, out);
    social_profiles(&judged, out);
    asset_divergence(&judged, out);
    font_consistency(&judged, out);
    terminology(&judged, out);
    voice(&judged, out);
}

fn norm_text(s: &str) -> String {
    html::collapse(&s.to_lowercase())
}

/// The first canonical link of a page, resolved to an absolute URL.
fn canonical_abs(ctx: &Ctx<'_>) -> Option<String> {
    ctx.doc
        .opens("link")
        .into_iter()
        .find(|(_, t)| t.rel_has("canonical"))
        .and_then(|(_, t)| t.attr("href"))
        .and_then(|h| crawl_plan::resolve(&ctx.page.url, h))
}

/// Groups of two or more indices that share a non-empty key.
fn groups_by(keys: Vec<Option<String>>) -> Vec<Vec<usize>> {
    let mut map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, key) in keys.into_iter().enumerate() {
        if let Some(k) = key.filter(|k| !k.is_empty()) {
            map.entry(k).or_default().push(i);
        }
    }
    map.into_values().filter(|g| g.len() >= 2).collect()
}

fn urls_of(judged: &[&Ctx<'_>], group: &[usize]) -> String {
    group
        .iter()
        .take(5)
        .filter_map(|&i| judged.get(i))
        .map(|c| c.page.url.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn duplicates(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let titles = groups_by(
        judged
            .iter()
            .map(|c| Some(norm_text(&c.page.analysis.title)))
            .collect(),
    );
    if !titles.is_empty() {
        let pages: usize = titles.iter().map(Vec::len).sum();
        warn(
            out,
            CORE,
            "CORE_TITLE_UNIQUE",
            format!(
                "{} duplicate title(s) affecting {pages} pages",
                titles.len()
            ),
            None,
            true,
        );
    }

    for group in groups_by(
        judged
            .iter()
            .map(|c| Some(norm_text(&c.page.analysis.meta_description)))
            .collect(),
    )
    .iter()
    .take(LIST_CAP)
    {
        warn(
            out,
            CONTENT,
            "CONTENT_DUPLICATE_DESCRIPTION",
            format!(
                "{} pages share one meta description: {}",
                group.len(),
                urls_of(judged, group)
            ),
            judged.get(group[0]).map(|c| c.page.url.as_str()),
            true,
        );
    }

    for group in groups_by(
        judged
            .iter()
            .map(|c| {
                c.doc
                    .headings()
                    .into_iter()
                    .find(|h| h.level == 1 && !h.text.is_empty())
                    .map(|h| norm_text(&h.text))
            })
            .collect(),
    )
    .iter()
    .take(LIST_CAP)
    {
        warn(
            out,
            CONTENT,
            "CONTENT_DUPLICATE_H1",
            format!(
                "{} pages share one H1: {}",
                group.len(),
                urls_of(judged, group)
            ),
            judged.get(group[0]).map(|c| c.page.url.as_str()),
            true,
        );
    }

    for group in groups_by(
        judged
            .iter()
            .map(|c| c.page.analysis.og.get("title").map(|t| norm_text(t)))
            .collect(),
    )
    .iter()
    .take(LIST_CAP)
    {
        warn(
            out,
            SOCIAL,
            "SOCIAL_DUPLICATE_OG",
            format!(
                "{} pages share one og:title: {}",
                group.len(),
                urls_of(judged, group)
            ),
            judged.get(group[0]).map(|c| c.page.url.as_str()),
            false,
        );
    }

    // Exact body copy. A group is fine when every other member canonicalises to one member.
    let bodies: Vec<Option<String>> = judged
        .iter()
        .map(|c| {
            let visible = c.doc.visible();
            (text::word_count(&visible) >= MIN_WORDS_EXACT).then(|| {
                let mut hasher = DefaultHasher::new();
                norm_text(&visible).hash(&mut hasher);
                format!("{:x}", hasher.finish())
            })
        })
        .collect();
    for group in groups_by(bodies).iter().take(LIST_CAP) {
        let canonicals: Vec<Option<String>> = group
            .iter()
            .filter_map(|&i| judged.get(i))
            .map(|c| canonical_abs(c).map(|u| text::norm_url(&u)))
            .collect();
        let resolved = group.iter().any(|&target| {
            judged.get(target).is_some_and(|t| {
                let target_url = text::norm_url(&t.page.url);
                canonicals.iter().enumerate().all(|(k, canon)| {
                    group[k] == target || canon.as_deref() == Some(target_url.as_str())
                })
            })
        });
        if !resolved {
            warn(
                out,
                CONTENT,
                "CONTENT_DUPLICATE_EXACT",
                format!(
                    "{} pages share identical body text: {}",
                    group.len(),
                    urls_of(judged, group)
                ),
                judged.get(group[0]).map(|c| c.page.url.as_str()),
                true,
            );
        }
    }
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn near_duplicates(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let candidates: Vec<(usize, u64, String)> = judged
        .iter()
        .enumerate()
        .take(NEAR_DUP_PAGES)
        .filter_map(|(i, c)| {
            let visible = c.doc.visible();
            if text::word_count(&visible) < MIN_WORDS_NEAR {
                return None;
            }
            text::simhash(&visible).map(|h| (i, h, norm_text(&visible)))
        })
        .collect();
    let mut parent: Vec<usize> = (0..candidates.len()).collect();
    for a in 0..candidates.len() {
        for b in a + 1..candidates.len() {
            if text::hamming(candidates[a].1, candidates[b].1) <= NEAR_DUP_BITS {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if ra != rb {
                    parent[rb] = ra;
                }
            }
        }
    }
    let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for k in 0..candidates.len() {
        let root = find(&mut parent, k);
        clusters.entry(root).or_default().push(k);
    }
    for members in clusters.values().filter(|m| m.len() >= 2).take(LIST_CAP) {
        let distinct: BTreeSet<&str> = members.iter().map(|&k| candidates[k].2.as_str()).collect();
        if distinct.len() < 2 {
            continue;
        }
        let urls: Vec<&str> = members
            .iter()
            .take(5)
            .filter_map(|&k| judged.get(candidates[k].0).map(|c| c.page.url.as_str()))
            .collect();
        let first = urls.first().copied();
        let message = format!(
            "{} pages have nearly identical main text ({} distinct texts): {}",
            members.len(),
            distinct.len(),
            urls.join(", ")
        );
        if distinct.len() >= 10 {
            super::fail(out, CONTENT, "CONTENT_DUPLICATE_NEAR", message, first, true);
        } else {
            warn(out, CONTENT, "CONTENT_DUPLICATE_NEAR", message, first, true);
        }
    }
}

/// Page type for the norm: the first path segment, or `home`.
fn page_type(url: &str) -> String {
    text::path_lower(url)
        .trim_matches('/')
        .split('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("home")
        .to_string()
}

fn median(sorted: &[i64]) -> i64 {
    sorted.get(sorted.len() / 2).copied().unwrap_or(0)
}

fn thin_vs_norm(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    if judged.len() < 10 {
        return;
    }
    let mut groups: BTreeMap<String, Vec<(&str, i64)>> = BTreeMap::new();
    for c in judged {
        groups
            .entry(page_type(&c.page.url))
            .or_default()
            .push((c.page.url.as_str(), c.page.analysis.word_count as i64));
    }
    for (kind, members) in &groups {
        if members.len() < 8 {
            continue;
        }
        let mut words: Vec<i64> = members.iter().map(|(_, w)| *w).collect();
        words.sort_unstable();
        let mid = median(&words);
        if mid <= 0 {
            continue;
        }
        let within = members
            .iter()
            .filter(|(_, w)| *w >= mid / 2 && *w <= mid * 2)
            .count();
        if within * 10 < members.len() * 7 {
            continue;
        }
        let mut deviations: Vec<i64> = words.iter().map(|w| (w - mid).abs()).collect();
        deviations.sort_unstable();
        let mad = median(&deviations) as f64;
        let scale = (1.4826 * mad).max(mid as f64 / 10.0);
        for (url, w) in members {
            let gap = (mid - *w) as f64;
            if *w >= 300 && (*w as f64) < mid as f64 / 2.0 && gap > 3.0 * scale {
                warn(
                    out,
                    CONTENT,
                    "CONTENT_THIN_VS_SITE",
                    format!("{w} words against the {kind} norm of {mid} words"),
                    Some(*url),
                    true,
                );
            }
        }
    }
}

/// The text after the last title separator, which the site uses for its brand.
fn last_segment(title: &str) -> Option<String> {
    let mut best: Option<(usize, usize)> = None;
    for sep in SEPARATORS {
        if let Some(p) = title.rfind(sep) {
            match best {
                Some((bp, _)) if bp >= p => {}
                _ => best = Some((p, sep.len())),
            }
        }
    }
    let (p, len) = best?;
    let segment = title.get(p + len..)?.trim();
    (!segment.is_empty()).then(|| segment.to_string())
}

fn title_pattern(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let titled: Vec<(&Ctx<'_>, &str)> = judged
        .iter()
        .filter_map(|c| {
            let t = c.page.analysis.title.trim();
            (!t.is_empty()).then_some((*c, t))
        })
        .collect();
    if titled.len() < 10 {
        return;
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, t) in &titled {
        if let Some(seg) = last_segment(t) {
            *counts.entry(seg).or_insert(0) += 1;
        }
    }
    let Some((brand, n)) = counts.iter().max_by_key(|(_, n)| **n) else {
        return;
    };
    if *n * 10 < titled.len() * 7 {
        return;
    }
    let brand = brand.clone();
    let deviants: Vec<&str> = titled
        .iter()
        .filter(|(c, _)| !c.is_start)
        .filter(|(_, t)| last_segment(t).as_deref() != Some(brand.as_str()))
        .map(|(c, _)| c.page.url.as_str())
        .collect();
    if deviants.is_empty() {
        return;
    }
    warn(
        out,
        CONTENT,
        "CONTENT_TITLE_PATTERN",
        format!(
            "{} of {} titled page(s) break the site's title template (brand \"{brand}\" last): {}",
            deviants.len(),
            titled.len(),
            deviants
                .iter()
                .take(5)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        ),
        None,
        true,
    );
}

fn canonical_loops(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let map: HashMap<String, String> = judged
        .iter()
        .filter_map(|c| {
            canonical_abs(c).map(|cn| (text::norm_url(&c.page.url), text::norm_url(&cn)))
        })
        .collect();
    for c in judged {
        let me = text::norm_url(&c.page.url);
        let Some(first) = map.get(&me) else {
            continue;
        };
        if *first == me {
            continue;
        }
        let mut cur = first.clone();
        let mut looped = false;
        for _ in 0..10 {
            if cur == me {
                looped = true;
                break;
            }
            match map.get(&cur) {
                Some(next) if *next != cur => cur = next.clone(),
                _ => break,
            }
        }
        if looped {
            warn(
                out,
                CORE,
                "CORE_CANONICAL_LOOP",
                "Canonical chain leads back to this page",
                Some(c.page.url.as_str()),
                true,
            );
        }
    }
}

fn canonical_drift(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let items: Vec<String> = judged.iter().filter_map(|c| canonical_abs(c)).collect();
    if items.len() < 10 {
        return;
    }
    let total = items.len();
    let axes: [(&str, fn(&str) -> &'static str); 4] = [
        ("scheme", |u| {
            if text::origin_of(u).is_some_and(|o| o.starts_with("https")) {
                "https"
            } else {
                "http"
            }
        }),
        ("host", |u| {
            if text::host_lower(u).starts_with("www.") {
                "www"
            } else {
                "apex"
            }
        }),
        ("trailing slash", |u| {
            let p = text::path_lower(u);
            if p.len() > 1 && p.ends_with('/') {
                "slash"
            } else {
                "no slash"
            }
        }),
        ("tracking parameters", |u| {
            let q = url::Url::parse(u)
                .ok()
                .and_then(|p| p.query().map(str::to_ascii_lowercase));
            let tracked = q.is_some_and(|q| {
                ["utm_", "gclid=", "fbclid=", "msclkid="]
                    .iter()
                    .any(|t| q.contains(t))
            });
            if tracked {
                "tracked"
            } else {
                "clean"
            }
        }),
    ];
    let mut drift = Vec::new();
    for (name, form) in axes {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for item in &items {
            *counts.entry(form(item)).or_insert(0) += 1;
        }
        let dominant = counts.values().copied().max().unwrap_or(0);
        if counts.len() > 1 && dominant * 10 >= total * 7 {
            drift.push(format!("{name} ({} of {total} differ)", total - dominant));
        }
    }
    if !drift.is_empty() {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_FORM_DRIFT",
            format!("Canonical URLs drift on: {}", drift.join(", ")),
            None,
            true,
        );
    }
}

fn social_profiles(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let linked = judged.iter().any(|c| {
        c.doc.opens("a").iter().any(|(_, a)| {
            a.attr("href")
                .and_then(|h| crawl_plan::resolve(&c.page.url, h))
                .is_some_and(|abs| {
                    let host = text::host_lower(&abs);
                    SOCIAL_PROFILE_HOSTS
                        .iter()
                        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
                })
        })
    });
    if !linked {
        warn(
            out,
            SOCIAL,
            "SOCIAL_PROFILES",
            format!(
                "No social media profile links found across {} pages",
                judged.len()
            ),
            None,
            false,
        );
    }
}

/// Outlier pages for one axis: the value most pages agree on is the norm, and pages declaring
/// a different value diverge. Needs ten declaring pages and 70% agreement.
fn axis_outliers(values: &[(usize, String)]) -> Vec<(usize, String, String)> {
    if values.len() < 10 {
        return Vec::new();
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, v) in values {
        *counts.entry(v.as_str()).or_insert(0) += 1;
    }
    let Some((norm, n)) = counts.iter().max_by_key(|(_, n)| **n) else {
        return Vec::new();
    };
    if *n * 10 < values.len() * 7 {
        return Vec::new();
    }
    let norm = norm.to_string();
    values
        .iter()
        .filter(|(_, v)| *v != norm && counts.get(v.as_str()).copied().unwrap_or(0) >= 2)
        .map(|(i, v)| (*i, v.clone(), norm.clone()))
        .collect()
}

fn asset_divergence(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let favicons: Vec<(usize, String)> = judged
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.page.analysis.favicon.clone().map(|f| (i, f)))
        .collect();
    let theme: Vec<(usize, String)> = judged
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            c.doc
                .opens("meta")
                .into_iter()
                .find(|(_, t)| {
                    t.attr("name")
                        .is_some_and(|n| n.eq_ignore_ascii_case("theme-color"))
                })
                .and_then(|(_, t)| t.attr("content"))
                .map(|v| (i, v.trim().to_ascii_lowercase()))
        })
        .collect();
    // An og:image on a per-page content type is correct; only the shared fallback is judged.
    let images: Vec<(usize, String)> = judged
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.article)
        .filter_map(|(i, c)| {
            c.page
                .analysis
                .og
                .get("image")
                .and_then(|img| crawl_plan::resolve(&c.page.url, img))
                .map(|img| (i, img))
        })
        .collect();

    for (axis, values) in [
        ("favicon", favicons),
        ("theme-color", theme),
        ("og:image", images),
    ] {
        for (i, value, norm) in axis_outliers(&values).into_iter().take(LIST_CAP) {
            let Some(c) = judged.get(i) else {
                continue;
            };
            warn(
                out,
                SOCIAL,
                "SOCIAL_ASSET_DIVERGENCE",
                format!("Declares {axis} \"{value}\" but the site norm is \"{norm}\""),
                Some(c.page.url.as_str()),
                true,
            );
        }
    }
}

/// Primary family names declared in a CSS fragment, skipping generic and icon fonts.
fn font_families(css: &str) -> Vec<String> {
    let lower = css.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(p) = lower.get(from..).and_then(|s| s.find("font-family:")) {
        let start = from + p + "font-family:".len();
        let value: &str = lower.get(start..).unwrap_or("");
        let end = value
            .find(|c: char| c == ';' || c == '}')
            .unwrap_or(value.len());
        let first = value
            .get(..end)
            .unwrap_or("")
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(|c: char| c == '"' || c == '\'')
            .trim()
            .to_string();
        let icon =
            first.contains("awesome") || first.contains("material") || first.contains("icon");
        if !first.is_empty()
            && !first.contains("var(")
            && !icon
            && !GENERIC_FONTS.contains(&first.as_str())
        {
            out.push(first);
        }
        from = start;
        if from >= lower.len() {
            break;
        }
    }
    out
}

fn font_consistency(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    let mut families: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut declaring = 0usize;
    for c in judged {
        let mut css = String::new();
        for (_, tag) in c.doc.opens_all() {
            if let Some(style) = tag.attr("style") {
                css.push_str(style);
                css.push(' ');
            }
        }
        for (idx, _) in c.doc.opens("style") {
            css.push_str(&c.doc.text_inside(idx));
            css.push(' ');
        }
        let page_families = font_families(&css);
        if !page_families.is_empty() {
            declaring += 1;
        }
        for fam in page_families {
            families.entry(fam).or_default().insert(c.page.url.as_str());
        }
    }
    if families.len() > 4 {
        let names: Vec<&str> = families.keys().map(String::as_str).collect();
        let message = format!(
            "{} font families in use (limit 4): {}",
            families.len(),
            names.join(", ")
        );
        if families.len() > 8 {
            super::fail(out, CONTENT, "CONTENT_FONT_SPRAWL", message, None, true);
        } else {
            warn(out, CONTENT, "CONTENT_FONT_SPRAWL", message, None, true);
        }
    }
    if declaring >= 5 {
        for (fam, pages) in families.iter().filter(|(_, p)| p.len() == 1).take(LIST_CAP) {
            warn(
                out,
                CONTENT,
                "CONTENT_FONT_SPRAWL",
                format!("Font family \"{fam}\" is used on one page only"),
                pages.iter().next().copied(),
                true,
            );
        }
    }
}

/// Occurrences of a phrase (one or more words) in a token list.
fn count_phrase(tokens: &[String], phrase: &str) -> usize {
    let parts: Vec<&str> = phrase.split(' ').collect();
    if parts.len() == 1 {
        return tokens.iter().filter(|t| t.as_str() == phrase).count();
    }
    tokens
        .windows(parts.len())
        .filter(|w| w.iter().zip(&parts).all(|(a, b)| a == b))
        .count()
}

fn terminology(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    if judged.len() < 10 {
        return;
    }
    // Per concept: total uses, pages using it, and uses per spelling.
    let mut totals: Vec<(usize, usize, BTreeMap<&str, usize>)> =
        CONCEPTS.iter().map(|_| (0, 0, BTreeMap::new())).collect();
    for c in judged {
        let visible = c.doc.visible();
        let raw: Vec<String> = visible
            .split_whitespace()
            .map(|w| {
                w.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '-')
                    .to_string()
            })
            .collect();
        let lower: Vec<String> = raw.iter().map(|w| w.to_lowercase()).collect();
        for (k, (_, spellings, case_sensitive)) in CONCEPTS.iter().enumerate() {
            let tokens = if *case_sensitive { &raw } else { &lower };
            let mut page_uses = 0usize;
            for s in spellings.iter() {
                let n = count_phrase(tokens, s);
                if n > 0 {
                    let entry = &mut totals[k];
                    *entry.2.entry(*s).or_insert(0) += n;
                    page_uses += n;
                }
            }
            if page_uses > 0 {
                totals[k].0 += page_uses;
                totals[k].1 += 1;
            }
        }
    }
    let mut issues: Vec<String> = Vec::new();
    for (k, (label, _, _)) in CONCEPTS.iter().enumerate() {
        let (total, pages, spellings) = &totals[k];
        if *total < 10 || *pages < 3 {
            continue;
        }
        let Some((dominant, top)) = spellings.iter().max_by_key(|(_, n)| **n) else {
            continue;
        };
        if *top * 10 < total * 7 {
            continue;
        }
        for (spelling, n) in spellings {
            if spelling != dominant && *n > 0 {
                issues.push(format!(
                    "uses \"{spelling}\" where the site mostly says \"{dominant}\" ({} of {total} {label} uses)",
                    n
                ));
            }
        }
    }
    if !issues.is_empty() {
        let message = format!("Inconsistent terminology: {}", issues.join("; "));
        if issues.len() >= 3 {
            super::fail(out, CONTENT, "CONTENT_TERMINOLOGY", message, None, true);
        } else {
            warn(out, CONTENT, "CONTENT_TERMINOLOGY", message, None, true);
        }
    }
}

fn voice(judged: &[&Ctx<'_>], out: &mut Vec<Finding>) {
    if judged.len() < 10 {
        return;
    }
    let mut scores: Vec<(&str, f64)> = Vec::new();
    for c in judged {
        let path = text::path_lower(&c.page.url);
        if ["privacy", "terms", "imprint", "legal", "cookie"]
            .iter()
            .any(|w| path.contains(w))
        {
            continue;
        }
        if let Some(score) = text::flesch(&c.doc.visible()) {
            scores.push((c.page.url.as_str(), score));
        }
    }
    if scores.len() < 10 {
        return;
    }
    let mut sorted: Vec<f64> = scores.iter().map(|(_, s)| *s).collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted[sorted.len() / 2];
    let clustered = sorted.iter().filter(|s| (**s - mid).abs() <= 15.0).count();
    if clustered * 10 < sorted.len() * 7 {
        return;
    }
    let mut deviations: Vec<f64> = sorted.iter().map(|s| (s - mid).abs()).collect();
    deviations.sort_by(|a, b| a.total_cmp(b));
    let scale = (1.4826 * deviations[deviations.len() / 2]).max(5.0);
    for (url, score) in scores {
        let gap = score - mid;
        if gap.abs() >= 25.0 && gap.abs() >= 3.0 * scale {
            warn(
                out,
                CONTENT,
                "CONTENT_VOICE_CONSISTENCY",
                format!(
                    "Flesch {score:.0} against the site norm of {mid:.0} ({} than the rest of the site)",
                    if gap < 0.0 { "harder to read" } else { "easier to read" }
                ),
                Some(url),
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::site_checks;
    use super::super::tests::{inputs, test_page, test_page_with};
    use super::*;

    fn page_html(title: &str, desc: &str, body: &str) -> String {
        format!(
            "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title>\
             <meta name=\"description\" content=\"{desc}\"><link rel=\"canonical\" href=\"https://example.test/\">\
             </head><body><h1>{title}</h1>{body}</body></html>"
        )
    }

    fn filler(n: usize) -> String {
        "The product helps teams plan their work and share progress with clear steps. ".repeat(n)
    }

    fn site_codes(pages: Vec<crate::seo_audit::CrawledPage>) -> BTreeSet<&'static str> {
        let site = inputs("https://example.test/", pages);
        site_checks(&site).iter().map(|f| f.code).collect()
    }

    #[test]
    fn duplicate_titles_and_descriptions_across_pages() {
        let a = test_page(
            "https://example.test/a",
            &page_html(
                "Same Title For Two Pages Here",
                "Shared description",
                &filler(40),
            ),
        );
        let b = test_page(
            "https://example.test/b",
            &page_html(
                "Same Title For Two Pages Here",
                "Shared description",
                &filler(40),
            ),
        );
        let codes = site_codes(vec![a, b]);
        assert!(codes.contains("CORE_TITLE_UNIQUE"));
        assert!(codes.contains("CONTENT_DUPLICATE_DESCRIPTION"));
        assert!(codes.contains("CONTENT_DUPLICATE_EXACT"));
    }

    #[test]
    fn distinct_pages_do_not_duplicate() {
        let a = test_page(
            "https://example.test/a",
            &page_html(
                "First distinct page title text",
                "First description text",
                &filler(40),
            ),
        );
        let b = test_page(
            "https://example.test/b",
            &page_html(
                "Second distinct page title text",
                "Second description text",
                "Completely different words about gardens and rivers and mountains. "
                    .repeat(20)
                    .as_str(),
            ),
        );
        let codes = site_codes(vec![a, b]);
        assert!(!codes.contains("CORE_TITLE_UNIQUE"));
        assert!(!codes.contains("CONTENT_DUPLICATE_EXACT"));
    }

    #[test]
    fn canonical_loop_is_detected() {
        let a = test_page_with(
            "https://example.test/a",
            200,
            "<!DOCTYPE html><html><head><link rel=\"canonical\" href=\"https://example.test/b\"></head><body><h1>a</h1></body></html>",
            Vec::new(),
        );
        let b = test_page_with(
            "https://example.test/b",
            200,
            "<!DOCTYPE html><html><head><link rel=\"canonical\" href=\"https://example.test/a\"></head><body><h1>b</h1></body></html>",
            Vec::new(),
        );
        assert!(site_codes(vec![a, b]).contains("CORE_CANONICAL_LOOP"));
    }

    #[test]
    fn title_template_outlier() {
        let mut pages = Vec::new();
        for i in 0..11 {
            let title = format!("Page number {i} of the guide | Acme Widgets");
            pages.push(test_page(
                &format!("https://example.test/p{i}"),
                &page_html(&title, "d", &filler(5)),
            ));
        }
        pages.push(test_page(
            "https://example.test/odd",
            &page_html("Stray title with no brand here", "d", &filler(5)),
        ));
        assert!(site_codes(pages).contains("CONTENT_TITLE_PATTERN"));
    }

    #[test]
    fn thin_page_against_type_norm() {
        let mut pages = Vec::new();
        for i in 0..9 {
            pages.push(test_page(
                &format!("https://example.test/blog/p{i}"),
                &page_html(&format!("Blog post {i} about things"), "d", &filler(120)),
            ));
        }
        // About 400 words: above the 300 floor, well under half the blog norm.
        pages.push(test_page(
            "https://example.test/blog/thin",
            &page_html("Thin blog post about nothing", "d", &filler(30)),
        ));
        assert!(site_codes(pages).contains("CONTENT_THIN_VS_SITE"));
    }

    #[test]
    fn social_profiles_missing_site_wide() {
        let a = test_page(
            "https://example.test/a",
            &page_html("Title of the first page here", "d", &filler(40)),
        );
        assert!(site_codes(vec![a]).contains("SOCIAL_PROFILES"));
        let with = test_page(
            "https://example.test/b",
            &page_html(
                "Second page title text here",
                "d",
                "<a href=\"https://www.linkedin.com/company/x\">in</a>",
            ),
        );
        assert!(!site_codes(vec![with]).contains("SOCIAL_PROFILES"));
    }

    #[test]
    fn font_families_skip_generic_and_icons() {
        let fams = font_families("font-family: 'Inter', sans-serif; font-family: serif; font-family: 'Font Awesome 6 Free';");
        assert_eq!(fams, vec!["inter".to_string()]);
    }

    #[test]
    fn last_segment_reads_brand() {
        assert_eq!(last_segment("Pricing | Acme").as_deref(), Some("Acme"));
        assert_eq!(last_segment("Plain title").as_deref(), None);
    }

    #[test]
    fn terminology_split_is_reported() {
        let mut pages = Vec::new();
        for i in 0..12 {
            let body = if i < 9 {
                "<p>Click sign in to continue.</p>"
            } else {
                "<p>Click log in to continue.</p>"
            };
            pages.push(test_page(
                &format!("https://example.test/t{i}"),
                &page_html(
                    &format!("Terminology page {i} title here"),
                    "d",
                    &format!("{body}{}", filler(10)),
                ),
            ));
        }
        assert!(site_codes(pages).contains("CONTENT_TERMINOLOGY"));
    }
}
