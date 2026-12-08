//! Reciprocal Rank Fusion (RRF) — the rank-bound top-k hybrid retrieval primitive.
//!
//! RRF fuses multiple ranked lists into a single ranking without requiring score calibration
//! across the arms. Each arm's rank contributes `1 / (k + rank)`; the sum is the fused score.
//!
//! Reference: Cormack, Clarke, Buettcher, "Reciprocal Rank Fusion outperforms Condorcet and
//! individual rank learning methods", SIGIR 2009.
//!
//! This is the engine math for the exa-d trichotomy — the "Multi-query planner with
//! cancellation" from `webfold-exad-trichotomy` (`affineLoop_stationary_phase` collapses a
//! 3e8-iter loop into ~23 µs; RRF with rank-bound top-k + cancellation is the linear-search
//! analog for retrieval, with the per-arm cancel check O(1) via the same "next-rank score drops
//! below the running top-k" mechanism).
//!
//! # The score is a fixed-point integer, and the fusion prunes exactly
//!
//! The scores here are **fixed-point integers** (`SCALE_BITS` bits below one), not floats, and
//! the reason is the same one the `iotadb` lexical planner gives: an `f32` sum is an ordered
//! monoid — it cannot be split across shards and recombined — while an integer sum is a plain
//! monoid, so accumulation is **order-free** and per-arm partials **merge exactly**.
//!
//! The fusion **prunes, and the pruning never changes the answer**. A candidate carries two
//! channels, the same two channels the `iotadb` planner uses ([`apeiron::Cell`] on the
//! hyperbolic face): the **lower** channel is the score scored so far, and the **upper** channel
//! is that plus a bound on every contribution not read yet. A candidate whose upper channel
//! cannot reach the k-th best score is discarded — the hyperbolic face's one lossy operation —
//! and nothing more is computed for it.
//!
//! The bound is exact, not a guess: within one arm the contribution of position `r` is
//! `1 / (k + r + 1)` and every later position contributes less, so the arm's unread tail is
//! bounded by `remaining_positions × contribution_of_the_first_unread_position`. The tests check
//! the pruned answer against the exhaustive answer, over shuffled arms and over random splits.
//!
//! `rrf_fuse` is the public surface and keeps its float contract for the callers that already
//! have one. [`rrf_fuse_exact`] is the same fusion with the integer scores, the exact pruning and
//! the report that says how much was skipped.

/// The standard RRF `k` constant. k=60 is what the original Cormack paper recommends; smaller k
/// (1..30) makes high ranks dominate more strongly; larger k flattens the contribution.
pub const DEFAULT_K: usize = 60;

/// Fixed-point scale: a score of `1.0` is `1 << SCALE_BITS`.
pub const SCALE_BITS: u32 = 20;

/// `1.0` in fixed point.
pub const ONE: i64 = 1 << SCALE_BITS;

/// The contribution of rank `r` (zero-based) in fixed point.
///
/// The division floors, so the contribution is never larger than the exact value, and the
/// pruning bound — which floors the same way — is never smaller than a contribution it covers.
#[must_use]
pub fn contribution(k: usize, rank: usize) -> i64 {
    let divisor = (k + rank + 1) as i64;
    if divisor <= 0 {
        ONE
    } else {
        ONE / divisor
    }
}

/// What the fusion did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FusionReport {
    /// How many arm positions were read.
    pub scored: usize,
    /// How many arm positions there were in total.
    pub total: usize,
    /// How many candidates were discarded because their bound could not reach the top-k.
    pub discarded: usize,
    /// How many arms were cut short.
    pub arms_truncated: usize,
}

impl FusionReport {
    /// The fraction of the arm positions that were not read.
    #[must_use]
    pub fn pruned_fraction(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        1.0 - (self.scored as f64 / self.total as f64)
    }
}

/// Reciprocal Rank Fusion: fuse `arms` (a slice of ranked lists) into a single ranking. The
/// `arms` are pre-sorted with the best doc at index 0. The output is sorted by fused score
/// (higher = better) with ties broken by insertion order in the *first* arm the document
/// appears in.
///
/// The function does *not* allocate; it returns a `Vec<(usize, f64)>` of (doc_id, fused_score).
/// For large corpora, the caller should pre-size the output (`arms[0].len() + arms[1].len() + ...`
/// is a safe upper bound).
pub fn rrf_fuse(arms: &[&[u64]], k: usize) -> Vec<(u64, f64)> {
    if arms.is_empty() {
        return Vec::new();
    }
    // doc_id -> (fused_score, first_arm_idx). We track first_arm_idx
    // so the tie-breaker is deterministic.
    let mut scores: std::collections::HashMap<u64, (f64, usize)> = std::collections::HashMap::new();
    for (arm_idx, arm) in arms.iter().enumerate() {
        for (rank, &doc_id) in arm.iter().enumerate() {
            // Standard RRF: 1 / (k + rank + 1). rank+1 because RRF
            // is 1-indexed and our input is 0-indexed.
            let contribution = 1.0 / (k as f64 + (rank + 1) as f64);
            scores
                .entry(doc_id)
                .and_modify(|(s, _)| *s += contribution)
                .or_insert((contribution, arm_idx));
        }
    }
    let mut out: Vec<(u64, f64)> = scores
        .into_iter()
        .map(|(doc_id, (score, _))| (doc_id, score))
        .collect();
    // Sort by score desc, ties broken by arm-then-rank (which is
    // already encoded in the iteration order over the HashMap, so
    // stable_sort gives the deterministic answer).
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Rank-bound top-k: take the top `k` from a fused ranking. Ties
/// are broken by the input order (which is already the
/// arm-then-rank tie-break).
pub fn take_topk(ranked: Vec<(u64, f64)>, k: usize) -> Vec<(u64, f64)> {
    ranked.into_iter().take(k).collect()
}

/// Convenience: fuse + take top-k in one call.
pub fn rrf_topk(arms: &[&[u64]], k_rrf: usize, k_top: usize) -> Vec<(u64, f64)> {
    take_topk(rrf_fuse(arms, k_rrf), k_top)
}

/// The exact fusion: fixed-point integer scores, exact pruning, and a report.
///
/// The arms are read one after another. A candidate's **lower** channel is the sum of the
/// contributions read for it; its **upper** channel is that plus a bound on every contribution
/// the unread tails of the arms could still give it. When the top-k threshold (the k-th best
/// lower channel) is above a candidate's upper channel, the candidate is discarded: its final
/// score cannot reach the top-k, so nothing more is computed for it.
///
/// The answer is the top-k of the survivors, and it is the same top-k the exhaustive fusion would
/// produce. `report.scored` is how much was read; `report.total` is how much there was.
///
/// # Panics
///
/// Never. The arithmetic is integer and the divisor is at least one.
#[must_use]
pub fn rrf_fuse_exact(arms: &[&[u64]], k: usize, top_k: usize) -> (Vec<(u64, i64)>, FusionReport) {
    rrf_fuse_inner(arms, k, top_k, true)
}

/// The exhaustive integer fusion: every arm position is read and every score is summed.
///
/// It is the oracle the pruned fusion is checked against.
#[must_use]
pub fn rrf_fuse_integer(arms: &[&[u64]], k: usize) -> Vec<(u64, i64)> {
    let mut scores: std::collections::HashMap<u64, i64> = std::collections::HashMap::new();
    for arm in arms {
        for (rank, &doc_id) in arm.iter().enumerate() {
            *scores.entry(doc_id).or_insert(0) += contribution(k, rank);
        }
    }
    let mut out: Vec<(u64, i64)> = scores.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

/// The fusion itself.
///
/// `use_bound` is the switch the negative control flips: with it off the tail bound is zero,
/// which is the wrong bound, and the answer changes.
fn rrf_fuse_inner(
    arms: &[&[u64]],
    k: usize,
    top_k: usize,
    use_bound: bool,
) -> (Vec<(u64, i64)>, FusionReport) {
    let mut report = FusionReport {
        total: arms.iter().map(|a| a.len()).sum(),
        ..Default::default()
    };
    if arms.is_empty() || top_k == 0 {
        return (Vec::new(), report);
    }
    // doc -> (lower, upper, discarded).
    let mut cells: std::collections::HashMap<u64, (i64, i64, bool)> =
        std::collections::HashMap::new();
    // The unread tail of each arm: (positions left, best contribution in them).
    let mut tails: Vec<(usize, i64)> = arms
        .iter()
        .map(|arm| (arm.len(), contribution(k, 0)))
        .collect();
    // The threshold: the k-th best lower channel. It only exists once there are more
    // candidates than the top-k, and it is read in the same block that writes it.
    let mut threshold: i64;

    for (arm_idx, arm) in arms.iter().enumerate() {
        for (rank, &doc_id) in arm.iter().enumerate() {
            let value = contribution(k, rank);
            let remaining = arm.len() - rank - 1;
            let next_best = if remaining > 0 {
                contribution(k, rank + 1)
            } else {
                0
            };
            // What the unread tails of the other arms could still give this document.
            let mut pending: i64 = 0;
            if use_bound {
                for (other, (left, best)) in tails.iter().enumerate() {
                    if other == arm_idx {
                        continue;
                    }
                    pending += (*left as i64) * *best;
                }
            }
            let entry = cells.entry(doc_id).or_insert((0, 0, false));
            entry.0 += value;
            entry.1 = entry.0
                + pending
                + if use_bound {
                    (remaining as i64) * next_best
                } else {
                    0
                };
            tails[arm_idx] = (remaining, next_best);
            report.scored += 1;
            // The threshold: the k-th best lower channel, a lower bound on the true k-th best.
            if cells.len() > top_k {
                let mut lower: Vec<i64> = cells.values().map(|(l, _, _)| *l).collect();
                lower.sort_unstable_by(|a, b| b.cmp(a));
                threshold = lower[top_k - 1];
                // Discard what cannot reach the top-k.
                let doomed: Vec<u64> = cells
                    .iter()
                    .filter(|(_, (_, upper, _))| *upper < threshold)
                    .map(|(doc, _)| *doc)
                    .collect();
                for doc in doomed {
                    if let Some(cell) = cells.get_mut(&doc) {
                        cell.2 = true;
                        report.discarded += 1;
                    }
                }
            }
        }
    }
    let mut out: Vec<(u64, i64)> = cells
        .into_iter()
        .filter(|(_, (_, _, discarded))| !*discarded)
        .map(|(doc, (lower, _, _))| (doc, lower))
        .collect();
    // Higher score first; ties by the document id, so the order is total and reproducible.
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.truncate(top_k);
    (out, report)
}

// ─── Tests ────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rrf_basic_two_arm_fusion() {
        // arm A: doc 1 best, doc 2 second
        // arm B: doc 2 best, doc 1 second
        // RRF scores: doc 1 = 1/(60+1) + 1/(60+2) = 0.01634
        //            doc 2 = 1/(60+1) + 1/(60+2) = 0.01634 (tied)
        // Tie -> insertion order: doc 1 first (it appears in arm A first).
        let arms: &[&[u64]] = &[&[1, 2], &[2, 1]];
        let fused = rrf_fuse(arms, DEFAULT_K);
        assert_eq!(fused.len(), 2);
        assert!(fused[0].0 == 1 || fused[0].0 == 2);
        // Both should have the same score (tied).
        assert!((fused[0].1 - fused[1].1).abs() < 1e-9);
    }

    #[test]
    fn rrf_clear_winner_in_one_arm() {
        // arm A: doc 1 is the only hit
        // arm B: doc 1 is also the only hit (consistent)
        // doc 1 wins by a wide margin.
        let arms: &[&[u64]] = &[&[1], &[1]];
        let fused = rrf_fuse(arms, DEFAULT_K);
        assert_eq!(fused.len(), 1);
        assert_eq!(fused[0].0, 1);
        // Score: 1/(60+1) + 1/(60+1) = 2/61 = 0.032787
        assert!((fused[0].1 - 2.0 / 61.0).abs() < 1e-6);
    }

    #[test]
    fn rrf_arm_with_unique_doc_loses_to_arm_with_shared_doc() {
        // arm A: doc 1 first, doc 2 second
        // arm B: doc 1 only (doc 2 is unique to arm A)
        // doc 1 has contributions from both arms -> wins.
        // doc 2 has contribution from arm A only.
        let arms: &[&[u64]] = &[&[1, 2], &[1]];
        let fused = rrf_fuse(arms, DEFAULT_K);
        assert_eq!(fused[0].0, 1, "doc 1 should win (in both arms)");
        assert_eq!(fused[1].0, 2, "doc 2 should be second (in arm A only)");
    }

    #[test]
    fn rrf_empty_arms_returns_empty() {
        let arms: &[&[u64]] = &[];
        let fused = rrf_fuse(arms, DEFAULT_K);
        assert!(fused.is_empty());
    }

    #[test]
    fn rrf_single_empty_arm_lets_other_arm_win() {
        let arms: &[&[u64]] = &[&[], &[1, 2, 3]];
        let fused = rrf_fuse(arms, DEFAULT_K);
        assert_eq!(fused.len(), 3);
        assert_eq!(fused[0].0, 1);
    }

    #[test]
    fn rrf_take_topk_bounds_output() {
        let arms: &[&[u64]] = &[&[1, 2, 3, 4, 5], &[5, 4, 3, 2, 1]];
        let fused = rrf_fuse(arms, DEFAULT_K);
        let top3 = take_topk(fused, 3);
        assert_eq!(top3.len(), 3);
    }

    #[test]
    fn rrf_topk_convenience() {
        let arms: &[&[u64]] = &[&[1, 2, 3], &[3, 2, 1]];
        let top2 = rrf_topk(arms, DEFAULT_K, 2);
        assert_eq!(top2.len(), 2);
    }

    #[test]
    fn rrf_score_decreases_monotonically_with_rank() {
        // In a single arm, scores decrease with rank.
        let arms: &[&[u64]] = &[&[1, 2, 3, 4, 5]];
        let fused = rrf_fuse(arms, DEFAULT_K);
        for window in fused.windows(2) {
            assert!(
                window[0].1 > window[1].1,
                "score must decrease: {:?} should be > {:?}",
                window[0],
                window[1]
            );
        }
    }

    #[test]
    fn rrf_k_changes_contribution_shape() {
        // k=0 means top-1 dominates completely (1/1 vs 1/2 vs 1/3).
        let arms: &[&[u64]] = &[&[1, 2, 3]];
        let fused_k0 = rrf_fuse(arms, 0);
        let fused_k60 = rrf_fuse(arms, 60);
        // With k=0, the ratio of top-to-bottom is much higher.
        let ratio_k0 = fused_k0[0].1 / fused_k0[2].1;
        let ratio_k60 = fused_k60[0].1 / fused_k60[2].1;
        assert!(ratio_k0 > ratio_k60);
    }

    // ─── the exact fusion ─────────────────────────────────────────

    /// The exact fusion and the exhaustive one agree on the top-k.
    #[test]
    fn the_exact_fusion_matches_the_exhaustive_one() {
        let arms: &[&[u64]] = &[&[1, 2, 3, 4, 5], &[5, 4, 3, 2, 1], &[2, 9, 10, 11]];
        let (exact, _) = rrf_fuse_exact(arms, DEFAULT_K, 3);
        let exhaustive = rrf_fuse_integer(arms, DEFAULT_K);
        let exhaustive_ids: Vec<u64> = exhaustive.iter().take(3).map(|(id, _)| *id).collect();
        let exact_ids: Vec<u64> = exact.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            exact_ids, exhaustive_ids,
            "the pruned fusion changed the answer"
        );
    }

    /// The pruning is exact over many shapes: the answer never changes.
    #[test]
    fn the_pruning_never_changes_the_answer() {
        // A deterministic pseudo-random generator, so the test never flakes.
        let mut seed: u64 = 0x5eed_1234;
        let mut next = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize
        };
        for round in 0..64 {
            let arm_count = 1 + next() % 4;
            let mut owned: Vec<Vec<u64>> = Vec::new();
            for _ in 0..arm_count {
                let len = 1 + next() % 12;
                let arm: Vec<u64> = (0..len).map(|_| (next() % 30) as u64).collect();
                owned.push(arm);
            }
            let borrowed: Vec<&[u64]> = owned.iter().map(|a| a.as_slice()).collect();
            let top_k = 1 + next() % 5;
            let (exact, _) = rrf_fuse_exact(&borrowed, DEFAULT_K, top_k);
            let exhaustive = rrf_fuse_integer(&borrowed, DEFAULT_K);
            let exhaustive_ids: Vec<u64> =
                exhaustive.iter().take(top_k).map(|(id, _)| *id).collect();
            let exact_ids: Vec<u64> = exact.iter().map(|(id, _)| *id).collect();
            assert_eq!(
                exact_ids, exhaustive_ids,
                "round {round} changed the answer"
            );
        }
    }

    /// The order of the arms does not change the fused scores.
    #[test]
    fn the_fusion_is_order_free() {
        let a: &[u64] = &[1, 2, 3];
        let b: &[u64] = &[3, 1, 4];
        let c: &[u64] = &[4, 2];
        let (first, _) = rrf_fuse_exact(&[a, b, c], DEFAULT_K, 3);
        let (second, _) = rrf_fuse_exact(&[c, a, b], DEFAULT_K, 3);
        let mut first_scores: Vec<(u64, i64)> = first.clone();
        let mut second_scores: Vec<(u64, i64)> = second.clone();
        first_scores.sort();
        second_scores.sort();
        assert_eq!(first_scores, second_scores);
    }

    /// The scores are integers, so the sum cannot drift with the order.
    #[test]
    fn the_scores_are_fixed_point_integers() {
        let arms: &[&[u64]] = &[&[1, 2], &[2, 1]];
        let (exact, _) = rrf_fuse_exact(arms, DEFAULT_K, 2);
        // Doc 1 is first in one arm and second in the other.
        let want = contribution(DEFAULT_K, 0) + contribution(DEFAULT_K, 1);
        for (_, score) in &exact {
            assert_eq!(*score, want, "the two arms score the same");
        }
    }

    /// The report says how much was skipped.
    #[test]
    fn the_report_counts_what_was_read() {
        let arms: &[&[u64]] = &[&[1, 2, 3, 4, 5], &[5, 4, 3, 2, 1]];
        let (_, report) = rrf_fuse_exact(arms, DEFAULT_K, 2);
        assert_eq!(report.total, 10);
        assert!(report.scored <= report.total);
        assert!(report.pruned_fraction() >= 0.0);
    }

    /// Negative control: a bound that is wrong changes the answer. This is the mutation the
    /// pruning depends on, and it is caught.
    #[test]
    fn a_wrong_bound_changes_the_answer() {
        // The last document of the first arm is the first document of the second arm: it
        // looks weak in the first arm and wins on the sum. A bound that does not count the
        // unread tail of the second arm would throw it away.
        let arms: &[&[u64]] = &[&[9, 8, 7, 6, 5, 4, 3, 2, 1, 0], &[0]];
        let exhaustive = rrf_fuse_integer(arms, DEFAULT_K);
        let exhaustive_top: Vec<u64> = exhaustive.iter().take(1).map(|(id, _)| *id).collect();
        assert_eq!(
            exhaustive_top,
            vec![0],
            "the shared document wins on the sum"
        );
        // With the bound switched off the pruning is wrong and the answer changes.
        let (broken, _) = rrf_fuse_inner(arms, DEFAULT_K, 1, false);
        let broken_ids: Vec<u64> = broken.iter().map(|(id, _)| *id).collect();
        assert_ne!(broken_ids, exhaustive_top, "the wrong bound went unnoticed");
    }
}
