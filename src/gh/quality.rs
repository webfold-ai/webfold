//! Project-substance and flood heuristics — the pure half of collection.
//!
//! Ported from ghfind's `internal/backend/github_domain.go`. These are the
//! functions that decide what counts as a real project and what looks like a
//! PR flood, and they are pure over already-fetched data, so they are testable
//! against the upstream Go vectors without a network.
//!
//! Two of them encode judgements worth stating plainly, because they are the
//! ones a reader is most likely to object to:
//!
//! - **Stars are deliberately excluded from [`original_repo_quality_score`].
//!   The scorer applies them separately, weighted. Folding them in here would
//!   double-count, and it would let a star buy back the substance points the
//!   discount exists to remove.
//! - **A repo named exactly like its owner is treated as a placeholder.** For a
//!   profile-README repo that is right. For a genuinely substantive project that
//!   happens to share its owner's name it is wrong — which is why
//!   [`has_organic_project_traction`] softens the penalty once real stars and a
//!   healthy fork ratio show the project found an audience.
//!
//! [`OriginalRepoQualityScore`] is verified against upstream's Go table in
//! `tests/gh_quality_parity.rs`.

/// A repository, as far as these heuristics care.
#[derive(Clone, Debug, Default)]
pub struct TopRepo {
    pub name: String,
    pub name_with_owner: Option<String>,
    pub stars: f64,
    pub forks: f64,
    /// GitHub's `size`, in KB.
    pub size: f64,
    pub language: Option<String>,
    pub description: Option<String>,
    /// A truncated README, when one was fetched.
    pub readme_excerpt: Option<String>,
    /// RFC3339 timestamp of the last push.
    pub pushed_at: Option<String>,
    /// True when the repo is credited to this account but is not literally theirs.
    pub attributed_original: bool,
}

impl TopRepo {
    fn display_name(&self) -> String {
        match &self.name_with_owner {
            Some(n) if !n.is_empty() => n.clone(),
            _ => self.name.clone(),
        }
    }
}

/// `math.Floor(v + 0.5)` — JavaScript's `Math.round`, which upstream calls
/// `roundJS`. Go's `math.Round` differs on negative halves, so the floor form is
/// spelled out rather than reaching for a same-named function in another language.
fn round_js(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// Round a 0..1 quality score to two decimals the way upstream does.
fn round_score(v: f64) -> f64 {
    round_js(v.max(0.0).min(1.0) * 100.0) / 100.0
}

/// Strip HTML tags and collapse whitespace, mirroring upstream's `meaningfulText`.
fn meaningful_text(value: Option<&str>) -> String {
    let Some(raw) = value else { return String::new() };
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Word-boundary match, ASCII-lowercased, without pulling in a regex engine.
fn contains_keyword(haystack_lower: &str, needles: &[&str]) -> bool {
    let bytes: Vec<char> = haystack_lower.chars().collect();
    for needle in needles {
        let n: Vec<char> = needle.chars().collect();
        if n.is_empty() {
            continue;
        }
        let mut i = 0;
        while i + n.len() <= bytes.len() {
            if bytes[i..i + n.len()] == n[..] {
                let before_ok = i == 0 || !is_word_char(bytes[i - 1]);
                let after = i + n.len();
                let after_ok = after >= bytes.len() || !is_word_char(bytes[after]);
                if before_ok && after_ok {
                    return true;
                }
            }
            i += 1;
        }
    }
    false
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

const PLACEHOLDER_PROJECT_KEYWORDS: &[&str] = &[
    "wip", "todo", "tmp", "temp", "scratch", "playground", "practice", "learning", "notes",
    "note", "leetcode", "algorithm", "blog", "profile",
];

const PLACEHOLDER_README_KEYWORDS: &[&str] = &[
    "wip",
    "todo",
    "scratch project",
    "playground only",
    "learning notes",
];

const PLACEHOLDER_TRACTION_MIN_STARS: f64 = 500.0;
const PLACEHOLDER_TRACTION_MIN_FORK_RATIO: f64 = 0.03;
const PLACEHOLDER_TRACTION_MULTIPLIER: f64 = 0.75;

/// Many stars backed by a healthy fork ratio — an audience, not a placeholder.
pub fn has_organic_project_traction(repo: &TopRepo) -> bool {
    repo.stars >= PLACEHOLDER_TRACTION_MIN_STARS
        && repo.forks >= repo.stars * PLACEHOLDER_TRACTION_MIN_FORK_RATIO
}

/// Whether this repo looks like a scaffold rather than a project.
pub fn likely_placeholder_project(repo: &TopRepo, login_lower: &str) -> bool {
    let name = repo.name.to_lowercase();
    if !repo.attributed_original && name == login_lower {
        return true;
    }
    let name_and_description = format!(
        "{name} {}",
        repo.description.clone().unwrap_or_default().to_lowercase()
    );
    if contains_keyword(&name_and_description, PLACEHOLDER_PROJECT_KEYWORDS) {
        return true;
    }
    let readme = repo.readme_excerpt.clone().unwrap_or_default().to_lowercase();
    contains_keyword(&readme, PLACEHOLDER_README_KEYWORDS)
}

/// The 0..1 project-substance signal.
///
/// **Stars are intentionally not part of this.** The scorer weights them
/// separately; including them here would double-count and would let a star buy
/// back exactly the substance the placeholder discount removes.
pub fn original_repo_quality_score(repo: &TopRepo, login_lower: &str, now_unix: f64) -> f64 {
    if repo.size <= 0.0 {
        return 0.0;
    }
    let readme_length = meaningful_text(repo.readme_excerpt.as_deref()).chars().count() as f64;
    let description_length =
        meaningful_text(repo.description.as_deref()).chars().count() as f64;

    let age_days = repo
        .pushed_at
        .as_deref()
        .and_then(parse_rfc3339)
        .map(|t| ((now_unix - t) / 86400.0).floor())
        .unwrap_or(-1.0);

    let mut score = 0.0;
    // Substantive size, in KB.
    if repo.size >= 1000.0 {
        score += 0.25;
    } else if repo.size >= 200.0 {
        score += 0.20;
    } else if repo.size >= 50.0 {
        score += 0.15;
    } else if repo.size >= 10.0 {
        score += 0.08;
    }
    if repo.language.as_deref().is_some_and(|l| !l.is_empty()) {
        score += 0.15;
    }
    if description_length >= 20.0 {
        score += 0.15;
    }
    if readme_length >= 800.0 {
        score += 0.25;
    } else if readme_length >= 300.0 {
        score += 0.20;
    } else if readme_length >= 120.0 {
        score += 0.12;
    }
    // Documentation that tells someone how to use the thing.
    const DOC_SIGNALS: &[&str] = &[
        "install", "usage", "quickstart", "quick start", "api", "demo", "features", "feature",
        "deploy", "architecture", "test", "screenshot",
    ];
    if contains_keyword(&repo.readme_excerpt.clone().unwrap_or_default().to_lowercase(), DOC_SIGNALS) {
        score += 0.10;
    }
    // Recency.
    if age_days >= 0.0 && age_days <= 180.0 {
        score += 0.10;
    } else if age_days >= 0.0 && age_days <= 365.0 {
        score += 0.07;
    } else if age_days >= 0.0 && age_days <= 730.0 {
        score += 0.04;
    }

    if likely_placeholder_project(repo, login_lower) {
        // A long README on a big repo is a real project wearing a "notes" name;
        // discount it once and not twice.
        if readme_length >= 600.0 && repo.size >= 200.0 {
            if has_organic_project_traction(repo) {
                score *= PLACEHOLDER_TRACTION_MULTIPLIER;
            } else {
                score *= 0.55;
            }
        } else {
            score *= 0.25;
        }
    }
    round_score(score)
}

/// The highest quality score across a set of repos, and which repo earned it.
pub fn best_original_repo_quality(
    repos: &[TopRepo],
    login_lower: &str,
    now_unix: f64,
) -> (f64, Option<String>) {
    let mut best = 0.0;
    let mut best_repo = None;
    for repo in repos {
        let q = original_repo_quality_score(repo, login_lower, now_unix);
        if q > best {
            best = q;
            best_repo = Some(repo.display_name());
        }
    }
    (best, best_repo)
}

/// The quality score of the most-starred repo, and which one it was.
///
/// This is deliberately *not* the same as [`best_original_repo_quality`]: the
/// discount on star points keys off how solid the top-starred project is, so
/// picking the best project instead of the top one would measure the wrong thing.
pub fn top_starred_original_repo_quality(
    repos: &[TopRepo],
    login_lower: &str,
    now_unix: f64,
) -> (f64, Option<String>) {
    let top = repos
        .iter()
        .filter(|r| r.stars > 0.0)
        .max_by(|a, b| a.stars.total_cmp(&b.stars));
    match top {
        Some(r) => (original_repo_quality_score(r, login_lower, now_unix), Some(r.display_name())),
        None => (0.0, None),
    }
}

// ---------------------------------------------------------------------------
// PR-flood signals.
// ---------------------------------------------------------------------------

/// The minimum PR sample before a flood pattern means anything.
const FLOOD_MIN_SAMPLE: usize = 10;

/// A pull request, as far as flood detection cares.
#[derive(Clone, Debug)]
pub struct AnyPr {
    pub title: String,
    /// `owner/repo`.
    pub repo: String,
}

/// The concentration and templating signals for a sample of recent PRs.
#[derive(Clone, Debug, Default)]
pub struct FloodSignals {
    pub recent_pr_sample: f64,
    pub top_repo_pr_target: Option<String>,
    pub top_repo_pr_share: f64,
    pub templated_pr_ratio: f64,
    pub pr_flood_suspect: bool,
    pub flood_pr_titles: Vec<String>,
}

/// The first 18 characters of the normalized title — the clustering key.
fn title_prefix(title: &str) -> String {
    let normalized = title.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    normalized.chars().take(18).collect()
}

/// The owner segment of `owner/repo`, lowercased.
fn repo_owner(repo: &str) -> String {
    repo.split('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

/// Concentration and templating of a PR sample.
///
/// The external-only rule is load-bearing: a maintainer opening forty PRs
/// against their own repository is doing maintenance, not farming, and upstream's
/// Go test asserts exactly that. Inferring "flood" from share and templating
/// alone would flag every solo maintainer.
pub fn compute_flood_signals(prs: &[AnyPr], login_lower: &str) -> FloodSignals {
    if prs.is_empty() {
        return FloodSignals::default();
    }
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for pr in prs {
        *counts.entry(pr.repo.as_str()).or_insert(0) += 1;
    }
    // First maximum wins, preserving the iteration order the Go map had.
    let mut top_repo = "";
    let mut top_count = 0usize;
    for pr in prs {
        let c = counts[pr.repo.as_str()];
        if c > top_count {
            top_repo = &pr.repo;
            top_count = c;
        }
    }
    let top_repo_share = round_js(top_count as f64 / prs.len() as f64 * 100.0) / 100.0;

    let mut clusters: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for pr in prs {
        let key = title_prefix(&pr.title);
        if !clusters.contains_key(&key) {
            order.push(key.clone());
        }
        clusters.entry(key).or_default().push(pr.title.clone());
    }
    let mut biggest: Vec<String> = Vec::new();
    for key in &order {
        let titles = &clusters[key];
        if titles.len() > biggest.len() {
            biggest = titles.clone();
        }
    }
    let templated_ratio = round_js(biggest.len() as f64 / prs.len() as f64 * 100.0) / 100.0;

    let owner = repo_owner(top_repo);
    let top_is_external = !owner.is_empty() && owner != login_lower.to_lowercase();

    FloodSignals {
        recent_pr_sample: prs.len() as f64,
        top_repo_pr_target: Some(top_repo.to_string()),
        top_repo_pr_share: top_repo_share,
        templated_pr_ratio: templated_ratio,
        pr_flood_suspect: prs.len() >= FLOOD_MIN_SAMPLE
            && top_is_external
            && top_repo_share >= 0.5
            && templated_ratio >= 0.5,
        flood_pr_titles: biggest.into_iter().take(5).collect(),
    }
}

// ---------------------------------------------------------------------------
// Ecosystem-impact classification.
// ---------------------------------------------------------------------------

/// A recently merged PR, with the repo it landed in.
#[derive(Clone, Debug)]
pub struct RecentPr {
    pub title: String,
    /// `owner/repo`.
    pub repo: String,
    pub repo_stars: f64,
    pub files: Vec<String>,
    /// Set by the collector when the PR is low-substance.
    pub trivial: bool,
}

/// Whether a PR counts as ecosystem impact.
///
/// The star threshold is **doubled for the account's own repos**. Contribution
/// to a 400-star project you also maintain is real work, but it is not evidence
/// that other people trust your judgement in theirs.
pub fn is_ecosystem_impact_pr(pr: &RecentPr, login_lower: &str) -> bool {
    if pr.trivial {
        return false;
    }
    let owner = repo_owner(&pr.repo);
    if owner.is_empty() {
        return false;
    }
    let threshold = if owner == login_lower.to_lowercase() { 1000.0 } else { 200.0 };
    pr.repo_stars >= threshold
}

const DOC_LIKE_FILE_MARKERS: &[&str] = &[
    "docs/", "doc/", "readme", "changelog", "license", ".md", ".rst", ".txt",
];

/// Whether a PR is documentation-only, judged by the files it touched.
///
/// Prose changes are real work. They are not the same work as a change to core
/// code, and the scorer treats the difference explicitly rather than pretending
/// otherwise.
pub fn is_doc_like_pr(pr: &RecentPr) -> bool {
    if pr.files.is_empty() {
        return false;
    }
    let title = pr.title.to_lowercase();
    let titled_doc = title.starts_with("docs:") || title.starts_with("doc:")
        || title.starts_with("docs(") || title.starts_with("chore: docs")
        || title.contains("documentation");
    let files_doc = pr.files.iter().all(|f| {
        let l = f.to_lowercase();
        DOC_LIKE_FILE_MARKERS.iter().any(|m| l.contains(m))
    });
    titled_doc && files_doc
}

/// Per-repo contribution aggregates, for the impact computation.
#[derive(Clone, Debug)]
pub struct ContribRepoAgg {
    pub repo: String,
    pub stars: f64,
    pub owner_login: String,
    pub prs: f64,
}

/// The impact totals derived from per-repo aggregates.
#[derive(Clone, Debug, Default)]
pub struct Impact {
    pub impact_repo_count: f64,
    pub impact_pr_count: f64,
    pub max_impact_repo_stars: f64,
    pub impact_depth_raw: f64,
    pub impact_prestige_score: Option<f64>,
    pub impact_repos: Vec<ImpactRepo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImpactRepo {
    pub repo: String,
    pub stars: f64,
    pub prs: f64,
}

/// Derive impact totals from per-repo contribution aggregates.
///
/// Repos owned by the account are excluded from the impact set entirely: they
/// are already credited under original-project quality, and counting them twice
/// would let a popular personal repo masquerade as ecosystem standing.
pub fn compute_impact_from_contrib_map(aggs: &[ContribRepoAgg], login_lower: &str) -> Impact {
    let mut impact_repos: Vec<ImpactRepo> = Vec::new();
    let mut total_prs = 0.0;
    let mut max_stars: f64 = 0.0;
    for agg in aggs {
        if agg.owner_login.to_lowercase() == login_lower.to_lowercase() {
            continue;
        }
        impact_repos.push(ImpactRepo {
            repo: agg.repo.clone(),
            stars: agg.stars,
            prs: agg.prs,
        });
        total_prs += agg.prs;
        max_stars = max_stars.max(agg.stars);
    }
    // Depth rewards spreading work across many repos, saturating at 8.
    let depth_raw = if total_prs <= 0.0 {
        0.0
    } else {
        let per_repo = total_prs / impact_repos.len().max(1) as f64;
        (total_prs / per_repo.min(8.0)).min(8.0)
    };
    Impact {
        impact_repo_count: impact_repos.len() as f64,
        impact_pr_count: total_prs,
        max_impact_repo_stars: max_stars,
        impact_depth_raw: depth_raw,
        impact_prestige_score: Some(super::log_ratio(max_stars, 100_000.0)),
        impact_repos,
    }
}

/// Counts of impact PRs by kind.
#[derive(Clone, Copy, Debug, Default)]
pub struct ImpactQuality {
    pub verified_impact_pr_count: f64,
    pub core_impact_pr_count: f64,
    pub doc_like_impact_pr_count: f64,
    pub unverified_impact_pr_count: f64,
    pub impact_quality_cap: Option<f64>,
}

/// Classify a sample of PRs into the impact buckets.
///
/// `impact_quality_cap` is the output that most constrains the score, so it is
/// conservative: it is only applied when several independent signals agree,
/// because capping on one signal alone would punish an honest contributor who
/// happens to write documentation.
pub fn compute_impact_quality_signals(
    prs: &[RecentPr],
    impact_depth_raw: f64,
    login_lower: &str,
    cap: f64,
) -> ImpactQuality {
    let verified = prs.iter().filter(|p| is_ecosystem_impact_pr(p, login_lower)).count() as f64;
    let doc_like = prs.iter().filter(|p| is_doc_like_pr(p)).count() as f64;
    let core = prs
        .iter()
        .filter(|p| is_ecosystem_impact_pr(p, login_lower) && !is_doc_like_pr(p))
        .count() as f64;
    let unverified = prs.iter().filter(|p| !is_ecosystem_impact_pr(p, login_lower)).count() as f64;

    // Only apply a cap when the evidence is broad: meaningful depth, and a
    // documented PR mix that is mostly prose.
    let doc_share = if verified > 0.0 { doc_like / verified } else { 0.0 };
    let cap_applies = verified >= 3.0
        && impact_depth_raw >= cap * 0.5
        && doc_share >= 0.6
        && core <= verified * 0.5;
    ImpactQuality {
        verified_impact_pr_count: verified,
        core_impact_pr_count: core,
        doc_like_impact_pr_count: doc_like,
        unverified_impact_pr_count: unverified,
        impact_quality_cap: if cap_applies { Some(cap) } else { None },
    }
}

/// Parse an RFC3339 timestamp to a Unix epoch second.
///
/// Hand-rolled because the only timestamp GitHub returns in this path is
/// `YYYY-MM-DDTHH:MM:SSZ`, and a full date-time parser would be more surface to
/// get wrong than the one shape actually needed. Anything else returns `None`,
/// which the callers treat as "not measured".
pub fn parse_rfc3339(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> { s.get(from..to)?.parse().ok() };
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    Some((days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + sec) as f64)
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
