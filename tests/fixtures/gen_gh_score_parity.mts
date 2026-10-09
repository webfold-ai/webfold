// Generates tests/fixtures/gh_score_parity.json.
//
// The `expected` values come from ghfind's own TypeScript scorer, run
// unmodified under `node --experimental-strip-types`. The Rust test
// (webfold/tests/gh_score_parity.rs) re-scores each `input` and asserts it
// reproduces `expected` exactly.
//
// Re-run ONLY when the upstream formula changes:
//   node --experimental-strip-types scripts/gen_gh_score_parity.mts \
//     > ../webfold/tests/fixtures/gh_score_parity.json
//
// The generator is seeded, so the fixture is reproducible.
//
// NOTE: every required field is populated on every case. Upstream reads
// `max_impact_repo_stars` unguarded and yields NaN when it is absent; NaN
// serialises as `null` and cannot be compared against a number. Cases that
// exercise the *absent* case are asserted separately in the Rust test as a
// documented divergence (Rust treats absent as zero evidence, never NaN).

import { score, spamBotScore, tierFor } from "ghfind/src/lib/score.ts";
import { assessRisk } from "ghfind/src/lib/risk.ts";

/** mulberry32 — small, seeded, dependency-free. */
function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const CASE_COUNT = 500;

function makeMetrics(seed: number): any {
  const r = rng(seed);
  const int = (lo: number, hi: number) => lo + Math.floor(r() * (hi - lo + 1));
  const float = (lo: number, hi: number) => lo + r() * (hi - lo);
  const chance = (p: number) => r() < p;
  const pick = <T,>(xs: readonly T[]) => xs[Math.floor(r() * xs.length)];
  /** Present with probability `p`, else `undefined` — which JSON drops. */
  const opt = <T,>(v: T, p = 0.5) => (chance(p) ? v : undefined);

  const merged = int(0, 400);
  const closed = int(0, Math.max(1, merged));

  return {
    username: `dev${seed}`,
    profile_url: `https://github.com/dev${seed}`,
    avatar_url: null,
    name: `Dev ${seed}`,
    bio: chance(0.7) ? "builds things" : null,
    pronouns: null,
    company: null,
    account_age_years: float(0, 15),
    created_at: "2015-01-01T00:00:00Z",
    followers: int(0, 20000),
    following: int(0, 5000),
    public_repos: int(1, 300),
    fetched_repo_count: int(1, 200),
    original_repo_count: int(0, 100),
    nonempty_original_repo_count: int(0, 80),
    fork_repo_count: int(0, 150),
    empty_original_repo_count: int(0, 40),
    total_stars: int(0, 60000),
    max_stars: int(0, 20000),
    top_repo_engagement_ratio: opt(float(0, 0.12), 0.6),
    attributed_original_repo_count: opt(int(0, 50)),
    attributed_original_repo_stars: opt(int(0, 30000)),
    best_original_repo_quality_score: opt(float(0, 1), 0.8),
    best_original_repo_quality_repo: opt(null as string | null),
    top_starred_original_repo_quality_score: opt(float(0, 1), 0.8),
    top_starred_original_repo_quality_repo: opt(null as string | null),
    merged_pr_count: merged,
    workflow_landed_pr_count: opt(int(0, 20)),
    total_pr_count: merged + closed + int(0, 30),
    issues_created: int(0, 300),
    last_year_contributions: int(0, 4000),
    activity_type_count: int(0, 6),
    contribution_years_active: int(0, 6),
    days_since_last_activity: chance(0.9) ? int(0, 900) : null,
    recent_merged_pr_sample: int(0, 50),
    recent_trivial_pr_count: int(0, 30),
    recent_doc_like_pr_count: opt(int(0, 40)),
    recent_doc_like_pr_ratio: opt(float(0, 0.9)),
    recent_external_pr_sample: opt(int(0, 50)),
    recent_external_doc_like_pr_count: opt(int(0, 40)),
    recent_external_doc_like_pr_ratio: opt(float(0, 0.9)),
    external_trivial_pr_count: int(0, 40),
    max_impact_repo_stars: int(0, 200000),
    impact_prestige_score: opt(r(), 0.4),
    impact_pr_count: int(0, 100),
    workflow_landed_impact_pr_count: opt(int(0, 10)),
    impact_depth_raw: float(0, 12),
    impact_quality_cap: opt(pick([4, 8, 12, 16])),
    verified_impact_pr_count: opt(int(0, 50)),
    core_impact_pr_count: opt(int(0, 20)),
    doc_like_impact_pr_count: opt(int(0, 30)),
    unverified_impact_pr_count: opt(int(0, 30)),
    impact_repo_count: opt(int(0, 60)),
    impact_commit_count: opt(int(0, 900)),
    commit_contribution_aggregation_unavailable: opt(false, 0.2),
    merged_pr_contribution_aggregation_incomplete: opt(false, 0.2),
    star_inflation_suspect: chance(0.25),
    closed_unmerged_pr_count: closed,
    maintainer_closed_unmerged_pr_count: opt(closed),
    self_closed_external_pr_count: opt(int(0, 20)),
    self_closed_own_repo_pr_count: opt(int(0, 20)),
    unknown_closed_unmerged_pr_count: opt(int(0, 10)),
    pr_rejection_rate: r(),
    recent_pr_sample: int(0, 60),
    top_repo_pr_target: "some/repo",
    top_repo_pr_share: r(),
    templated_pr_ratio: r(),
    pr_flood_suspect: chance(0.25),
  };
}

const cases: unknown[] = [];

/**
 * Hand-written extremes. The random generator above clusters in the middle of
 * the distribution, so it never reaches the bottom tier and rarely reaches the
 * two-signal social synergy path. These cases pin both.
 */
function extremes(): any[] {
  const full: any = {
    username: "edge", profile_url: null, avatar_url: null, name: null, bio: null,
    pronouns: null, company: null, account_age_years: 0, created_at: null,
    followers: 0, following: 0, public_repos: 1, fetched_repo_count: 1,
    original_repo_count: 0, nonempty_original_repo_count: 0, fork_repo_count: 0,
    empty_original_repo_count: 0, total_stars: 0, max_stars: 0,
    top_repo_engagement_ratio: undefined, attributed_original_repo_count: undefined,
    attributed_original_repo_stars: undefined, attributed_original_repos: undefined,
    best_original_repo_quality_score: undefined, best_original_repo_quality_repo: null,
    top_starred_original_repo_quality_score: undefined,
    top_starred_original_repo_quality_repo: null,
    merged_pr_count: 0, workflow_landed_pr_count: undefined, total_pr_count: 0,
    issues_created: 0, last_year_contributions: 0, activity_type_count: 0,
    contribution_years_active: 0, days_since_last_activity: 0,
    recent_merged_pr_sample: 0, recent_trivial_pr_count: 0,
    recent_doc_like_pr_count: undefined, recent_doc_like_pr_ratio: undefined,
    recent_external_pr_sample: undefined, recent_external_doc_like_pr_count: undefined,
    recent_external_doc_like_pr_ratio: undefined, external_trivial_pr_count: 0,
    max_impact_repo_stars: 0, impact_prestige_score: undefined, impact_pr_count: 0,
    workflow_landed_impact_pr_count: undefined, impact_depth_raw: 0,
    impact_quality_cap: undefined, verified_impact_pr_count: undefined,
    core_impact_pr_count: undefined, doc_like_impact_pr_count: undefined,
    unverified_impact_pr_count: undefined, impact_repo_count: undefined,
    impact_commit_count: undefined,
    commit_contribution_aggregation_unavailable: undefined,
    merged_pr_contribution_aggregation_incomplete: undefined,
    star_inflation_suspect: false, closed_unmerged_pr_count: 0,
    maintainer_closed_unmerged_pr_count: undefined,
    self_closed_external_pr_count: undefined, self_closed_own_repo_pr_count: undefined,
    unknown_closed_unmerged_pr_count: undefined, pr_rejection_rate: 0,
    recent_pr_sample: 0, top_repo_pr_target: null, top_repo_pr_share: 0,
    templated_pr_ratio: 0, pr_flood_suspect: false,
  };
  return [
    { __case: "all-zeros", ...full },
    { __case: "ghost", ...full, public_repos: 2, fetched_repo_count: 2, followers: 1, account_age_years: 0.5 },
    {
      __case: "star-farmer", ...full, account_age_years: 4, bio: "x",
      public_repos: 60, fetched_repo_count: 60, nonempty_original_repo_count: 10,
      original_repo_count: 10, total_stars: 40000, max_stars: 30000,
      top_repo_engagement_ratio: 0.002, star_inflation_suspect: true,
      best_original_repo_quality_score: 0.05, top_starred_original_repo_quality_score: 0.05,
    },
    {
      // Both social signals carry real weight -> synergy. Note the shape: follow
      // farming is many-following/few-followers, NOT a big audience.
      __case: "social-synergy", ...full, account_age_years: 6, bio: "x",
      followers: 100, following: 40000, public_repos: 40, fetched_repo_count: 40,
      nonempty_original_repo_count: 6, total_stars: 20000, max_stars: 18000,
      top_repo_engagement_ratio: 0.003, star_inflation_suspect: true,
      best_original_repo_quality_score: 0.1, top_starred_original_repo_quality_score: 0.1,
      contribution_years_active: 3, last_year_contributions: 500,
      activity_type_count: 2, days_since_last_activity: 60,
    },
    {
      // Both signals observed, but star_raw == 0 (max_stars under the 500 floor),
      // so the pair collapses to notes and neither costs anything.
      __case: "social-single-anomaly", ...full, account_age_years: 6, bio: "x",
      followers: 50, following: 30000, public_repos: 20, fetched_repo_count: 20,
      nonempty_original_repo_count: 4, total_stars: 400, max_stars: 300,
      star_inflation_suspect: true, best_original_repo_quality_score: 0.4,
      top_starred_original_repo_quality_score: 0.4,
      contribution_years_active: 3, last_year_contributions: 200,
      activity_type_count: 2, days_since_last_activity: 60,
    },
    {
      __case: "follow-farmer-only", ...full, account_age_years: 6, bio: "x",
      followers: 100, following: 40000, public_repos: 20, fetched_repo_count: 20,
      nonempty_original_repo_count: 5, total_stars: 300, max_stars: 200,
    },
    {
      __case: "pr-flooder", ...full, account_age_years: 5, bio: "x",
      public_repos: 30, fetched_repo_count: 30, nonempty_original_repo_count: 4,
      original_repo_count: 4, merged_pr_count: 300, total_pr_count: 320,
      recent_merged_pr_sample: 40, external_trivial_pr_count: 30,
      maintainer_closed_unmerged_pr_count: 25, pr_rejection_rate: 0.6,
      recent_pr_sample: 40, top_repo_pr_share: 0.95, templated_pr_ratio: 0.9,
      pr_flood_suspect: true, followers: 50, following: 40, last_year_contributions: 3000,
      activity_type_count: 1, contribution_years_active: 2, max_stars: 100, total_stars: 200,
    },
    {
      __case: "doc-spam", ...full, account_age_years: 5, bio: "x",
      public_repos: 20, fetched_repo_count: 20, nonempty_original_repo_count: 5,
      original_repo_count: 5, merged_pr_count: 120, total_pr_count: 130,
      recent_external_pr_sample: 40, recent_external_doc_like_pr_count: 36,
      recent_external_doc_like_pr_ratio: 0.9, recent_merged_pr_sample: 40,
      impact_quality_cap: 3, core_impact_pr_count: 1, max_stars: 50, total_stars: 80,
      top_starred_original_repo_quality_score: 0.2, contribution_years_active: 3,
    },
    {
      __case: "bulk-low-prestige", ...full, account_age_years: 8, bio: "x",
      public_repos: 40, fetched_repo_count: 40, nonempty_original_repo_count: 6,
      original_repo_count: 6, merged_pr_count: 400, total_pr_count: 420,
      recent_merged_pr_sample: 50, max_stars: 300, total_stars: 600,
      followers: 200, following: 150, contribution_years_active: 5,
      last_year_contributions: 2000, activity_type_count: 3, days_since_last_activity: 20,
    },
    {
      __case: "social-only-dormant", ...full, account_age_years: 9, bio: "x",
      followers: 9000, following: 100, public_repos: 20, fetched_repo_count: 20,
      nonempty_original_repo_count: 3, original_repo_count: 3, total_stars: 100,
      max_stars: 80, best_original_repo_quality_score: 0.3,
      contribution_years_active: 1, days_since_last_activity: 900,
    },
    {
      __case: "top-tier", ...full, account_age_years: 12, bio: "maintainer",
      followers: 30000, following: 200, public_repos: 120, fetched_repo_count: 120,
      original_repo_count: 100, nonempty_original_repo_count: 100, total_stars: 90000,
      max_stars: 40000, top_repo_engagement_ratio: 0.06,
      best_original_repo_quality_score: 0.95, top_starred_original_repo_quality_score: 0.9,
      merged_pr_count: 350, total_pr_count: 360, issues_created: 250,
      last_year_contributions: 3000, activity_type_count: 5,
      contribution_years_active: 6, days_since_last_activity: 3,
      recent_merged_pr_sample: 50, max_impact_repo_stars: 120000,
      impact_pr_count: 80, impact_depth_raw: 11, core_impact_pr_count: 12,
      external_trivial_pr_count: 0, empty_original_repo_count: 0, fork_repo_count: 20,
    },
  ];
}

for (const edge of extremes()) {
  const s = score(edge);
  const risk = assessRisk(edge);
  cases.push({
    input: edge,
    expected: {
      sub_scores: s.sub_scores, base_score: s.base_score,
      total_penalty: s.total_penalty, final_score: s.final_score,
      tier: tierFor(s.final_score).tier,
      red_flags: s.red_flags.map((r: any) => ({ flag: r.flag, penalty: r.penalty })),
      risk_score: risk.risk_assessment.risk_score,
      risk_level: risk.risk_assessment.level,
      risk_confidence: risk.risk_assessment.confidence,
      risk_signals: risk.risk_assessment.signals.map((sig: any) => ({
        flag: sig.flag, family: sig.family, disposition: sig.disposition,
        severity: sig.severity, confidence: sig.confidence, penalty: sig.penalty,
      })),
      spam_bot_score: spamBotScore(edge),
    },
  });
}

for (let i = 1; i <= CASE_COUNT; i++) {
  const input = makeMetrics(i);
  const s = score(input);
  const risk = assessRisk(input);
  cases.push({
    input,
    expected: {
      sub_scores: s.sub_scores,
      base_score: s.base_score,
      total_penalty: s.total_penalty,
      final_score: s.final_score,
      tier: tierFor(s.final_score).tier,
      red_flags: s.red_flags.map((r: any) => ({ flag: r.flag, penalty: r.penalty })),
      risk_score: risk.risk_assessment.risk_score,
      risk_level: risk.risk_assessment.level,
      risk_confidence: risk.risk_assessment.confidence,
      risk_signals: risk.risk_assessment.signals.map((sig: any) => ({
        flag: sig.flag,
        family: sig.family,
        disposition: sig.disposition,
        severity: sig.severity,
        confidence: sig.confidence,
        penalty: sig.penalty,
      })),
      spam_bot_score: spamBotScore(input),
    },
  });
}

process.stdout.write(
  JSON.stringify({ generator: "ghfind/src/lib/score.ts + risk.ts", cases }, null, 1),
);
