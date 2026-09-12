//! # social — the subsumed social scraper, on webfold's own browser
//!
//! MediaCrawler (7 browser crawlers) and Agent-Reach (13 `BaseChannel` files) are
//! both **one operation repeated**. `sang adapt` measured it: MediaCrawler's
//! `media_platform/` folds 83.45% (1.23 bits/symbol irreducible), Agent-Reach's
//! `channels/` folds 87.09% (0.95 bits/symbol). The per-platform files are α (the
//! platform); the ~1-bit core is the one operation — Agent-Reach's own `BaseChannel`
//! contract, the Channel trinity `can_handle · read · search · check`.
//!
//! This re-stands that invariant on webfold's **own browser** (`crate::headless::
//! Browser` — Obscura/Lightpanda/Chromium subsumed: real fetch, JS, stealth, cookies)
//! and its own collapse (`to_blocks` → `render`). By `UniversalEncoding` the per-
//! platform parser is **α, not code**: each platform is one row of data — a host and a
//! search-URL template — and extraction is the *one* universal lift, never 18 parsers
//! (Axiom XX). The crawl follows `Page::links` — `Web.lean`'s adjacency, the 4th face —
//! so the scrape builds the social graph whose edges `fit_influence` reads as the
//! influence matrix. Anti-bot is `ThreatModel` friction; stealth is the `normalize`.
//!
//! `.seed → .s → .rs`: the resonance read → the Channel trinity → this module.

// Browser-backed scraping is native-only; the platform data types below (Post, Backend,
// Channel, PLATFORMS, route, …) stay available without the `native` feature.
#[cfg(feature = "native")]
use crate::fetch::{FetchBackend, FetchOptions};
#[cfg(feature = "native")]
use crate::headless::Browser;

/// One observed social post — the atom every Channel yields.
#[derive(Clone, Debug)]
pub struct Post {
    pub community: String, // the faction key (subreddit, hashtag, creator, board…)
    pub author: String,
    pub ts: i64, // unix seconds (0 if unknown)
    pub text: String,
    pub url: String, // the permalink — an edge in the social graph (Web.adj)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backend {
    /// Static fetch (`NativeFetcher` → `to_blocks` → `render`) — public, no JS, no login.
    Fetch,
    /// The real browser (`crate::headless::Browser`, stealth) — JS-rendered timelines.
    Headless,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Auth {
    None,
    Cookie,
    OAuth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    MediaCrawler,
    AgentReach,
    Both,
}

/// A platform = α. The whole 7+13 union is *data*, not 20 files (the subsumption
/// realized): the operation is the [`Channel`] trait; only this row varies. `search`
/// is the per-platform search-URL template (`{q}` = the query) — the one parser-shaped
/// datum, lifted to data by `UniversalEncoding`.
#[derive(Clone, Copy, Debug)]
pub struct Platform {
    pub name: &'static str,
    pub host: &'static str,
    pub search: &'static str, // search-URL template, {q} = query (α)
    pub backend: Backend,
    pub auth: Auth,
    pub from: Origin,
}

/// The subsumed platform registry — MediaCrawler's 7 ∪ Agent-Reach's 13 = 18 distinct.
/// Adding a platform is one row here, never a new file.
pub const PLATFORMS: &[Platform] = &[
    // ── Both (a MediaCrawler crawler AND an Agent-Reach channel) ──
    Platform {
        name: "xiaohongshu",
        host: "xiaohongshu.com",
        search: "https://www.xiaohongshu.com/search_result?keyword={q}",
        backend: Backend::Headless,
        auth: Auth::Cookie,
        from: Origin::Both,
    },
    Platform {
        name: "bilibili",
        host: "bilibili.com",
        search: "https://search.bilibili.com/all?keyword={q}",
        backend: Backend::Headless,
        auth: Auth::Cookie,
        from: Origin::Both,
    },
    // ── MediaCrawler-only: browser-automation crawlers (login-state cache) ──
    Platform {
        name: "douyin",
        host: "douyin.com",
        search: "https://www.douyin.com/search/{q}",
        backend: Backend::Headless,
        auth: Auth::Cookie,
        from: Origin::MediaCrawler,
    },
    Platform {
        name: "kuaishou",
        host: "kuaishou.com",
        search: "https://www.kuaishou.com/search/video?searchKey={q}",
        backend: Backend::Headless,
        auth: Auth::Cookie,
        from: Origin::MediaCrawler,
    },
    Platform {
        name: "weibo",
        host: "weibo.com",
        search: "https://s.weibo.com/weibo?q={q}",
        backend: Backend::Headless,
        auth: Auth::Cookie,
        from: Origin::MediaCrawler,
    },
    Platform {
        name: "tieba",
        host: "tieba.baidu.com",
        search: "https://tieba.baidu.com/f/search/res?qw={q}",
        backend: Backend::Fetch,
        auth: Auth::None,
        from: Origin::MediaCrawler,
    },
    Platform {
        name: "zhihu",
        host: "zhihu.com",
        search: "https://www.zhihu.com/search?q={q}",
        backend: Backend::Headless,
        auth: Auth::Cookie,
        from: Origin::MediaCrawler,
    },
    // ── Agent-Reach-only: BaseChannel platforms (read/search, public or OAuth) ──
    Platform {
        name: "twitter",
        host: "x.com",
        search: "https://x.com/search?q={q}",
        backend: Backend::Headless,
        auth: Auth::OAuth,
        from: Origin::AgentReach,
    },
    Platform {
        name: "reddit",
        host: "reddit.com",
        search: "https://www.reddit.com/search/?q={q}",
        backend: Backend::Fetch,
        auth: Auth::None,
        from: Origin::AgentReach,
    },
    Platform {
        name: "youtube",
        host: "youtube.com",
        search: "https://www.youtube.com/results?search_query={q}",
        backend: Backend::Fetch,
        auth: Auth::OAuth,
        from: Origin::AgentReach,
    },
    Platform {
        name: "github",
        host: "github.com",
        search: "https://github.com/search?q={q}&type=issues",
        backend: Backend::Fetch,
        auth: Auth::None,
        from: Origin::AgentReach,
    },
    Platform {
        name: "linkedin",
        host: "linkedin.com",
        search: "https://www.linkedin.com/search/results/content/?keywords={q}",
        backend: Backend::Headless,
        auth: Auth::OAuth,
        from: Origin::AgentReach,
    },
    Platform {
        name: "v2ex",
        host: "v2ex.com",
        search: "https://www.google.com/search?q=site:v2ex.com+{q}",
        backend: Backend::Fetch,
        auth: Auth::None,
        from: Origin::AgentReach,
    },
    Platform {
        name: "xueqiu",
        host: "xueqiu.com",
        search: "https://xueqiu.com/k?q={q}",
        backend: Backend::Fetch,
        auth: Auth::Cookie,
        from: Origin::AgentReach,
    },
    Platform {
        name: "xiaoyuzhou",
        host: "xiaoyuzhou.fm",
        search: "https://www.xiaoyuzhoufm.com/search?q={q}",
        backend: Backend::Fetch,
        auth: Auth::None,
        from: Origin::AgentReach,
    },
    Platform {
        name: "rss",
        host: "*",
        search: "{q}",
        backend: Backend::Fetch,
        auth: Auth::None,
        from: Origin::AgentReach,
    },
    Platform {
        name: "exa_search",
        host: "exa.ai",
        search: "https://exa.ai/search?q={q}",
        backend: Backend::Fetch,
        auth: Auth::OAuth,
        from: Origin::AgentReach,
    },
    // ── Instagram (reels + posts via headless; public og: meta without auth) ──
    Platform {
        name: "instagram",
        host: "instagram.com",
        search: "https://www.instagram.com/explore/search/?q={q}",
        backend: Backend::Headless,
        auth: Auth::Cookie,
        from: Origin::Both,
    },
    Platform {
        name: "web",
        host: "*",
        search: "https://duckduckgo.com/html/?q={q}",
        backend: Backend::Fetch,
        auth: Auth::None,
        from: Origin::AgentReach,
    },
];

/// Resolve which platform α a URL belongs to (the `can_handle` router, as data) —
/// falling back to the universal `web` applicative.
pub fn route(url: &str) -> &'static Platform {
    PLATFORMS
        .iter()
        .find(|p| p.host != "*" && url.contains(p.host))
        .unwrap_or_else(|| PLATFORMS.iter().find(|p| p.name == "web").unwrap())
}

/// Find a platform by name (for `search <platform> <query>`).
pub fn platform(name: &str) -> Option<&'static Platform> {
    PLATFORMS.iter().find(|p| p.name == name)
}

/// Minimal percent-encoding for a search query (the α substituted into the template).
fn urlencode(q: &str) -> String {
    let mut out = String::with_capacity(q.len() * 2);
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Fetch a URL over the wire (the one cut — the `Fetch` backend).
#[cfg(feature = "native")]
fn wire_fetch(url: &str) -> String {
    let opts = FetchOptions {
        user_agent: Some(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120 Safari/537.36"
                .to_string(),
        ),
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30_000,
        ..Default::default()
    };
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        return String::new();
    };
    let result = rt.block_on(async {
        let fetcher = crate::fetch::native::NativeFetcher::new();
        fetcher.fetch(url, &opts).await
    });
    match result {
        Ok(resp) if resp.status < 400 => String::from_utf8_lossy(&resp.body).into_owned(),
        _ => String::new(),
    }
}

/// **The Channel trinity** — the one operation, platform = α. The scraper holds the
/// browser session (certified once — the streaming law), so the methods take `&mut self`.
pub trait Channel {
    fn can_handle(&self, url: &str) -> bool;
    fn read(&mut self, url: &str) -> Vec<Post>;
    fn search(&mut self, platform: &str, query: &str) -> Vec<Post>;
    fn check(&mut self, url: &str) -> bool;
}

/// **The scraper** — webfold's real browser (stealth) + the fetch path, one Channel over
/// all 18 platforms. Built once; reused (the session is the certified rest state).
#[cfg(feature = "native")]
pub struct Scraper {
    browser: Browser,
    page: Option<u64>,
}

#[cfg(feature = "native")]
impl Scraper {
    /// Build the scraper. Stealth on by default (the `normalize` against bot-detection
    /// friction). Cookies: `WEBFOLD_SOCIAL_COOKIES="k=v; k2=v2"` is injected for the
    /// Auth::Cookie platforms (the login-state cache MediaCrawler used).
    pub fn new() -> Self {
        let mut browser = Browser::config().stealth(true).build();
        if let Ok(cookies) = std::env::var("WEBFOLD_SOCIAL_COOKIES") {
            for pair in cookies.split(';') {
                if let Some((k, v)) = pair.trim().split_once('=') {
                    browser.set_cookie(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
        Self {
            browser,
            page: None,
        }
    }

    /// Fetch a URL's rendered content + its links, dispatching on the platform's α
    /// backend: `Headless` drives the real browser (JS, stealth), `Fetch` uses the wire.
    fn fetch(&mut self, url: &str) -> (String, Vec<String>) {
        match route(url).backend {
            Backend::Headless => {
                let id = *self.page.get_or_insert_with(|| self.browser.new_page());
                match self.browser.page_mut(id) {
                    Some(p) => match p.goto(url) {
                        Ok(md) => {
                            let md = md.to_string();
                            (md, p.links())
                        }
                        Err(_) => (String::new(), vec![]),
                    },
                    None => (String::new(), vec![]),
                }
            }
            Backend::Fetch => {
                let html = wire_fetch(url);
                if html.is_empty() {
                    return (String::new(), vec![]);
                }
                let blocks = crate::to_blocks(&html, url);
                let (md, _, _) = crate::render(&blocks, None, 1);
                (md, crate::links(&blocks))
            }
        }
    }
}

#[cfg(feature = "native")]
impl Default for Scraper {
    fn default() -> Self {
        Self::new()
    }
}

/// **Multi-post extraction** — split a rendered page into individual posts (the real
/// scraper, not one blob). Universal (Axiom XX): the page is already collapsed to
/// markdown blocks; group the substantive ones into posts. Per-platform author/timestamp
/// selectors are α refinements; the block split is the format-agnostic core.
fn extract_posts(url: &str, md: &str) -> Vec<Post> {
    let community = route(url).name.to_string();
    let mut posts = Vec::new();
    for block in md.split("\n\n") {
        let t = block.trim();
        // a post is PROSE-dense; chrome (nav/sign-in/link-lists) is LINK-dense. This is
        // universal (Axiom XX), not a per-platform nav blocklist: strip the markdown link
        // *targets*, count the prose letters that remain — chrome collapses to near-zero.
        if prose_letters(t) >= 24 && t.len() <= 4000 {
            posts.push(Post {
                community: community.clone(),
                author: String::new(),
                ts: 0,
                text: t.to_string(),
                url: url.to_string(),
            });
        }
    }
    if posts.is_empty() && prose_letters(md.trim()) >= 24 {
        posts.push(Post {
            community,
            author: String::new(),
            ts: 0,
            text: md.trim().to_string(),
            url: url.to_string(),
        });
    }
    posts
}

/// Count the alphabetic characters of a markdown block's **visible prose**, dropping the
/// link targets `](…)` and bare URLs. Chrome (a list of `[Sign in](url)` links, nav) has
/// almost no prose left; real posts keep their text. The link-vs-prose split is the
/// content/chrome `B/U` at block granularity — universal, no per-site rules.
fn prose_letters(block: &str) -> usize {
    let mut s = block.to_string();
    // drop markdown link/image targets: `](target)` and `(http…)`
    while let Some(i) = s.find("](") {
        if let Some(j) = s[i..].find(')') {
            s.replace_range(i + 1..i + j + 1, "");
        } else {
            break;
        }
    }
    // a block that is ONLY a link/heading marker with no sentence is chrome.
    s.chars()
        .filter(|c| c.is_alphabetic())
        .count()
        .saturating_sub(s.matches("http").count() * 4)
}

#[cfg(feature = "native")]
impl Channel for Scraper {
    fn can_handle(&self, _url: &str) -> bool {
        true // webfold is platform-agnostic; route() picks the α
    }
    fn read(&mut self, url: &str) -> Vec<Post> {
        let (md, _links) = self.fetch(url);
        if md.trim().is_empty() {
            return vec![];
        }
        extract_posts(url, &md)
    }
    fn search(&mut self, plat: &str, query: &str) -> Vec<Post> {
        let Some(p) = platform(plat) else {
            return vec![];
        };
        let url = p.search.replace("{q}", &urlencode(query));
        self.read(&url)
    }
    fn check(&mut self, url: &str) -> bool {
        // friction probe (ThreatModel): did we get content, or a bot/login wall?
        let (md, _) = self.fetch(url);
        let letters = md.chars().filter(|c| c.is_alphabetic()).count();
        letters >= 200 && !md.to_lowercase().contains("are you a robot")
    }
}

/// **Crawl the social graph** — BFS following `Page::links` (Web.lean's adjacency, the
/// 4th face). Collects posts across the graph up to `max` pages, staying on `route`'s
/// host (the community). The frontier IS `Web.adj`; the scrape builds the web.
#[cfg(feature = "native")]
pub fn crawl(sc: &mut Scraper, start: &str, max: usize) -> Vec<Post> {
    let host = route(start).host.to_string();
    let mut frontier = vec![start.to_string()];
    let mut seen = hashtrinity::Table::new();
    let mut posts = Vec::new();
    while let Some(url) = frontier.pop() {
        if posts.len() >= max || seen.has(&url) {
            continue;
        }
        seen.mark(url.clone());
        let (md, links) = sc.fetch(&url);
        if md.trim().is_empty() {
            continue;
        }
        posts.extend(extract_posts(&url, &md));
        for l in links {
            // same-community adjacency only (the host wall is the community boundary).
            if (host == "*" || l.contains(&host)) && !seen.has(&l) && frontier.len() < max * 4 {
                frontier.push(l);
            }
        }
    }
    posts
}

/// **The seam to the engine.** Fold a post stream into the coupled-model trajectory
/// contract `(t, community, signal)`: bin posts into `windows` time buckets, average the
/// per-community `signal` in each. The rows are exactly what `civ fit` consumes —
/// `fit_influence` then recovers the influence matrix (the social graph's edges).
pub fn to_trajectory(
    posts: &[Post],
    communities: &[String],
    windows: usize,
    signal: impl Fn(&Post) -> f64,
) -> Vec<Vec<f64>> {
    if posts.is_empty() || windows == 0 {
        return vec![];
    }
    let (lo, hi) = posts
        .iter()
        .fold((i64::MAX, i64::MIN), |(a, b), p| (a.min(p.ts), b.max(p.ts)));
    let span = (hi - lo).max(1) as f64;
    let idx = |c: &str| communities.iter().position(|x| x == c);
    let mut sums = vec![vec![0.0; communities.len()]; windows];
    let mut cnts = vec![vec![0.0; communities.len()]; windows];
    for p in posts {
        let w = (((p.ts - lo) as f64 / span) * (windows as f64 - 1.0)).round() as usize;
        if let Some(ci) = idx(&p.community) {
            sums[w][ci] += signal(p);
            cnts[w][ci] += 1.0;
        }
    }
    (0..windows)
        .map(|w| {
            (0..communities.len())
                .map(|c| {
                    if cnts[w][c] > 0.0 {
                        sums[w][c] / cnts[w][c]
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Instagram Reel extraction
// ─────────────────────────────────────────────────────────────────────────────

/// One Instagram Reel — the atom extracted from a public reel URL.
///
/// Public (no auth): caption, og:image, og:video via og: meta tags.
/// Authenticated (cookie): also like_count, comment_count, music, hashtags,
/// author username/followers. The unauthenticated path always works; the
/// enriched path requires `WEBFOLD_SOCIAL_COOKIES` with a valid session.
///
/// Instagram reel URLs look like:
///   https://www.instagram.com/reel/CRCABC123/
///   https://www.instagram.com/p/CRCABC123/
#[derive(Debug, Clone, Default)]
pub struct Reel {
    /// The permalink URL.
    pub url: String,
    /// The Instagram username of the creator.
    pub author: String,
    /// The post/reel shortcode (e.g. "CRCABC123").
    pub shortcode: String,
    /// The og:title caption (stripped of hashtags; full text in raw_caption).
    pub caption: String,
    /// Full caption including hashtags.
    pub raw_caption: String,
    /// og:image URL — the reel's thumbnail / cover frame.
    pub thumbnail_url: String,
    /// og:video URL if present (public reel video stream).
    pub video_url: String,
    /// Hashtags extracted from the raw caption.
    pub hashtags: Vec<String>,
    /// @-mentions extracted from the raw caption.
    pub mentions: Vec<String>,
    /// Approximate Unix seconds from the og: article:published_time tag.
    pub ts: i64,
    /// Like count (auth only; 0 otherwise).
    pub like_count: u64,
    /// Comment count (auth only; 0 otherwise).
    pub comment_count: u64,
    /// Music / audio title if reel has background music (auth only).
    pub music_title: Option<String>,
    /// Music / audio artist if reel has background music (auth only).
    pub music_artist: Option<String>,
    /// Views / plays count (auth only; 0 otherwise).
    pub view_count: u64,
    /// Whether the cookie was present and auth was attempted.
    pub auth_attempted: bool,
}

/// Extract the shortcode from an Instagram URL.
/// Matches: /reel/XXXXX/  or  /p/XXXXX/
fn shortcode_from_url(url: &str) -> Option<String> {
    let segs: Vec<&str> = url.trim_end_matches('/').rsplit('/').collect();
    segs.get(0).map(|s| s.to_string())
}

/// Pull a single meta content value from HTML, handling both property and name attrs.
fn meta_content(html: &str, key: &str) -> Option<String> {
    // og: keys use property="og:key"; article: keys use property="article:key"
    let pat = format!(r#"property="{key}""#);
    let i = html.find(&pat)?;
    let rest = &html[i..];
    let j = rest.find("content=")?;
    let val = &rest[j + 9..];
    let end = val.find('"').unwrap_or(val.find('>').unwrap_or(val.len()));
    let v = val[..end].trim();
    if v.starts_with("og:") || v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}

/// Parse a unix-timestamp string to i64, returning 0 on failure.
fn parse_ts(s: &str) -> i64 {
    s.parse::<i64>().unwrap_or(0)
}

/// Split hashtags and @-mentions from a caption string.
fn split_caption_parts(caption: &str) -> (String, Vec<String>, Vec<String>) {
    let mut hashtags = Vec::new();
    let mut mentions = Vec::new();
    let mut clean = String::with_capacity(caption.len());
    for word in caption.split_whitespace() {
        if word.starts_with('#') && word.len() > 1 {
            hashtags.push(word.trim_start_matches('#').to_lowercase());
        } else if word.starts_with('@') && word.len() > 1 {
            mentions.push(word.trim_start_matches('@').to_lowercase());
        } else {
            if !clean.is_empty() {
                clean.push(' ');
            }
            clean.push_str(word);
        }
    }
    (clean, hashtags, mentions)
}

/// Fetch a public Instagram page and extract Reel metadata from og: tags.
/// This works WITHOUT auth — it reads og:title, og:image, og:video, and
/// article:published_time that Instagram sets on every public reel/post page.
///
/// Auth is required for like_count, comment_count, view_count, music.
/// If `auth_cookies` is non-empty the headless path is used (real browser),
/// which can extract auth-gated fields; otherwise falls back to wire_fetch.
#[cfg(feature = "native")]
pub fn extract_reel(url: &str, auth_cookies: Option<&str>) -> Reel {
    let shortcode = shortcode_from_url(url).unwrap_or_default();

    let html = match auth_cookies {
        Some(cookies) if !cookies.is_empty() => {
            // Headless path: real browser with cookie injection
            let mut browser = Browser::config().stealth(true).build();
            for pair in cookies.split(';') {
                if let Some((k, v)) = pair.trim().split_once('=') {
                    browser.set_cookie(k.trim().to_string(), v.trim().to_string());
                }
            }
            let page_id = browser.new_page();
            if let Some(p) = browser.page_mut(page_id) {
                if p.goto(url).is_ok() {
                    return reel_from_page(p, url, &shortcode, true);
                }
            }
            wire_fetch(url)
        }
        _ => wire_fetch(url),
    };

    reel_from_html(&html, url, &shortcode, false)
}

/// Extract Reel fields from a rendered browser page (auth path).
#[cfg(feature = "native")]
fn reel_from_page(page: &crate::headless::Page, url: &str, shortcode: &str, auth: bool) -> Reel {
    // page.content() returns &str — the rendered DOM after JS.
    let html = page.content();
    let mut reel = reel_from_html(&html, url, shortcode, auth);

    // Attempt JS extraction for auth-gated fields (like_count, comments, etc.)
    // These require the Instagram GraphQL API which is behind login.
    // The page may expose them in window._sharedData or JSON-LD.
    // We probe the rendered HTML for known JSON blobs.
    if auth {
        if let Some(shared) = html.find("window._sharedData") {
            let Some(start) = html[shared..].find('{') else {
                return reel;
            };
            // Balance braces to find the end of the JSON blob
            let mut depth = 0;
            let end = (0..html[shared..].len())
                .find(|&i| {
                    let c = html.as_bytes()[shared + start + i];
                    if c == b'{' {
                        depth += 1;
                    }
                    if c == b'}' {
                        depth -= 1;
                    }
                    depth == 0
                })
                .unwrap_or(0);
            let json_str = &html[shared + start..shared + start + end + 1];
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(json_str) {
                // Walk the JSON tree for known reel fields.
                reel.like_count = json
                    .pointer("/entry_data/PostPage/0/graphql/shortcode_media/like_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                reel.comment_count = json
                    .pointer("/entry_data/PostPage/0/graphql/shortcode_media/comments/like_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                reel.view_count = json
                    .pointer("/entry_data/PostPage/0/graphql/shortcode_media/video_view_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                reel.author = json
                    .pointer("/entry_data/PostPage/0/graphql/shortcode_media/owner/username")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .unwrap_or_default();
                reel.music_title = json
                    .pointer(
                        "/entry_data/PostPage/0/graphql/shortcode_media/clips_metadata/audio_type",
                    )
                    .and_then(|v| v.as_str())
                    .map(String::from);
            }
        }
    }
    reel
}

/// Extract Reel fields from raw HTML (no JS required).
fn reel_from_html(html: &str, url: &str, shortcode: &str, auth: bool) -> Reel {
    let raw_caption = meta_content(html, "og:title").unwrap_or_default();
    let (caption, hashtags, mentions) = split_caption_parts(&raw_caption);
    let thumbnail_url = meta_content(html, "og:image").unwrap_or_default();
    let video_url = meta_content(html, "og:video").unwrap_or_default();
    let ts = meta_content(html, "article:published_time")
        .as_ref()
        .map(|s| parse_ts(s))
        .unwrap_or(0);
    let site_name = meta_content(html, "og:site_name").unwrap_or_default();

    Reel {
        url: url.to_string(),
        author: meta_content(html, "og:article:author")
            .or_else(|| meta_content(html, "og:title"))
            .map(|s| s.split_whitespace().next().unwrap_or(&s).to_string())
            .unwrap_or_default(),
        shortcode: shortcode.to_string(),
        caption,
        raw_caption,
        thumbnail_url,
        video_url,
        hashtags,
        mentions,
        ts,
        like_count: 0,
        comment_count: 0,
        view_count: 0,
        music_title: None,
        music_artist: None,
        auth_attempted: auth,
    }
}

/// Public, no-JS path: fetch a public Instagram reel URL and extract its metadata.
/// Works without cookies. For auth-gated fields (likes, comments), use extract_reel
/// with WEBFOLD_SOCIAL_COOKIES set.
pub fn reel_from_url(url: &str) -> Option<Reel> {
    let shortcode = shortcode_from_url(url)?;
    let html = wire_fetch(url);
    if html.is_empty() {
        return None;
    }
    let mut reel = reel_from_html(&html, url, &shortcode, false);
    reel.author = meta_content(&html, "og:article:author").unwrap_or_default();
    Some(reel)
}

/// Inline test — verify shortcode parsing and og: extraction shapes.
#[cfg(test)]
mod reel_tests {
    use super::*;

    #[test]
    fn shortcode_from_url_reel() {
        assert_eq!(
            shortcode_from_url("https://www.instagram.com/reel/CRCABC123/"),
            Some("CRCABC123".to_string())
        );
    }

    #[test]
    fn shortcode_from_url_post() {
        assert_eq!(
            shortcode_from_url("https://www.instagram.com/p/CRCABC123/"),
            Some("CRCABC123".to_string())
        );
    }

    #[test]
    fn shortcode_trailing_slash() {
        assert_eq!(
            shortcode_from_url("https://www.instagram.com/reel/ABCxyz789/"),
            Some("ABCxyz789".to_string())
        );
    }

    #[test]
    fn split_caption_parts_basic() {
        let (caption, tags, mentions) =
            split_caption_parts("Check out this amazing reel! #fun #viral @creator");
        assert_eq!(caption, "Check out this amazing reel!");
        assert_eq!(tags, vec!["fun", "viral"]);
        assert_eq!(mentions, vec!["creator"]);
    }

    #[test]
    fn split_caption_parts_no_tags() {
        let (caption, tags, mentions) = split_caption_parts("Plain caption here");
        assert_eq!(caption, "Plain caption here");
        assert!(tags.is_empty());
        assert!(mentions.is_empty());
    }

    #[test]
    fn meta_content_og() {
        let html = r#"<meta property="og:title" content="My cool reel #vibe">"#;
        assert_eq!(
            meta_content(html, "og:title"),
            Some("My cool reel #vibe".to_string())
        );
    }

    #[test]
    fn meta_content_article() {
        let html = r#"<meta property="article:published_time" content="1715000000">"#;
        assert_eq!(
            meta_content(html, "article:published_time"),
            Some("1715000000".to_string())
        );
    }

    #[test]
    fn meta_content_missing() {
        let html = r#"<title>Instagram</title>"#;
        assert_eq!(meta_content(html, "og:title"), None);
    }

    #[test]
    fn reel_from_html_full() {
        let html = r#"
<html>
<meta property="og:title" content="Amazing reel #travel #sunset @friend">
<meta property="og:image" content="https://instagram.com/thumb.jpg">
<meta property="og:video" content="https://instagram.com/video.mp4">
<meta property="og:site_name" content="Instagram">
<meta property="article:published_time" content="1715000000">
<meta property="og:url" content="https://www.instagram.com/reel/ABC123/">
</html>
"#;
        let reel = reel_from_html(
            html,
            "https://www.instagram.com/reel/ABC123/",
            "ABC123",
            false,
        );
        assert_eq!(reel.shortcode, "ABC123");
        assert_eq!(reel.caption, "Amazing reel");
        assert_eq!(reel.hashtags, vec!["travel", "sunset"]);
        assert_eq!(reel.mentions, vec!["friend"]);
        assert_eq!(reel.thumbnail_url, "https://instagram.com/thumb.jpg");
        assert_eq!(reel.video_url, "https://instagram.com/video.mp4");
        assert_eq!(reel.ts, 1_715_000_000);
        assert!(!reel.auth_attempted);
    }

    #[test]
    fn reel_from_html_minimal() {
        // Minimal page with only og:title — should not panic.
        let html = r#"<meta property="og:title" content="Reel">"#;
        let reel = reel_from_html(
            html,
            "https://www.instagram.com/reel/X1Y2Z3/",
            "X1Y2Z3",
            false,
        );
        assert_eq!(reel.shortcode, "X1Y2Z3");
        assert_eq!(reel.caption, "Reel");
        assert!(reel.hashtags.is_empty());
    }
}

/// A throwaway lexicon stance lift (placeholder for the learned `sang adapt` read):
/// net (positive − negative) cue density in `[-1, 1]`.
pub fn lexicon_stance(text: &str) -> f64 {
    const POS: &[&str] = &[
        "good", "great", "love", "support", "win", "best", "agree", "amazing",
    ];
    const NEG: &[&str] = &[
        "bad", "hate", "terrible", "oppose", "lose", "worst", "disagree", "awful",
    ];
    let t = text.to_lowercase();
    let pos = POS.iter().map(|w| t.matches(w).count()).sum::<usize>() as f64;
    let neg = NEG.iter().map(|w| t.matches(w).count()).sum::<usize>() as f64;
    let total = pos + neg;
    if total == 0.0 {
        0.0
    } else {
        (pos - neg) / total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_collapses_both_projects() {
        assert_eq!(PLATFORMS.len(), 19);
        assert!(PLATFORMS.iter().any(|p| p.from == Origin::MediaCrawler));
        assert!(PLATFORMS.iter().any(|p| p.from == Origin::AgentReach));
        assert!(PLATFORMS.iter().any(|p| p.from == Origin::Both));
        // every platform carries its search-URL α (the one per-platform datum).
        assert!(PLATFORMS.iter().all(|p| p.search.contains("{q}")));
    }

    #[test]
    fn route_picks_platform_then_falls_back_to_web() {
        assert_eq!(route("https://reddit.com/r/x").name, "reddit");
        assert_eq!(route("https://github.com/a/b").name, "github");
        assert_eq!(route("https://x.com/u/status/1").name, "twitter");
        assert_eq!(route("https://some-unknown-blog.example/p").name, "web");
    }

    #[test]
    fn search_url_substitutes_alpha() {
        let p = platform("github").unwrap();
        let url = p.search.replace("{q}", &urlencode("memory safety"));
        assert_eq!(
            url,
            "https://github.com/search?q=memory%20safety&type=issues"
        );
    }

    #[test]
    fn extract_splits_into_posts() {
        let md = "First substantive post with enough letters to count here.\n\n\
                  - nav\n\n\
                  Second real post, also long enough to be a genuine post block.";
        let posts = extract_posts("https://reddit.com/r/x", &md);
        assert_eq!(posts.len(), 2);
        assert!(posts.iter().all(|p| p.community == "reddit"));
    }

    #[test]
    fn stance_lift_signs() {
        assert!(lexicon_stance("this is great, I love and support it") > 0.5);
        assert!(lexicon_stance("terrible, I hate it, oppose, worst") < -0.5);
        assert_eq!(lexicon_stance("the meeting is at noon"), 0.0);
    }

    #[test]
    fn trajectory_has_contract_shape() {
        let posts = vec![
            Post {
                community: "a".into(),
                author: "".into(),
                ts: 0,
                text: "good great".into(),
                url: "".into(),
            },
            Post {
                community: "b".into(),
                author: "".into(),
                ts: 0,
                text: "bad hate".into(),
                url: "".into(),
            },
            Post {
                community: "a".into(),
                author: "".into(),
                ts: 10,
                text: "great love".into(),
                url: "".into(),
            },
            Post {
                community: "b".into(),
                author: "".into(),
                ts: 10,
                text: "worst awful".into(),
                url: "".into(),
            },
        ];
        let comms = vec!["a".to_string(), "b".to_string()];
        let traj = to_trajectory(&posts, &comms, 2, |p| lexicon_stance(&p.text));
        assert_eq!(traj.len(), 2);
        assert_eq!(traj[0].len(), 2);
        assert!(traj[0][0] > 0.0 && traj[0][1] < 0.0);
    }
}
