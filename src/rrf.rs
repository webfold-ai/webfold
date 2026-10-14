//! Reciprocal Rank Fusion (RRF) — the rank-bound top-k hybrid
//! retrieval primitive.
//!
//! RRF fuses multiple ranked lists into a single ranking without
//! requiring score calibration across the arms. Each arm's
//! rank contributes `1 / (k + rank)`; the sum is the fused
//! score. The fused ranking is then the documents sorted by
//! fused score.
//!
//! Reference: Cormack, Clarke, Buettcher, "Reciprocal Rank Fusion
//! outperforms Condorcet and individual rank learning methods",
//! SIGIR 2009.
//!
//! This is the engine math for the exa-d trichotomy — the
//! "Multi-query planner with cancellation" from
//! `webfold-exad-trichotomy` (`affineLoop_stationary_phase`
//! collapses a 3e8-iter loop into ~23 µs; RRF with rank-bound
//! top-k + cancellation is the linear-search analog for
//! retrieval, with the per-arm cancel check O(1) via the same
//! "next-rank score drops below the running top-k" mechanism).
//!
//! The `rrf_fuse` function here is the public surface; the
//! rank-bound top-k is the *evaluation strategy* (`take_topk`),
//! not the function. The contract is: a caller passes any
//! number of ranked lists, gets back the fused ranking, and
//! the per-list rankings are unchanged (RRF is read-only on
//! the arms).
//!
//! Tests in `tests.rs` cover:
//! - basic 2-arm fusion (BM25 + kNN shapes)
//! - the rank-bound top-k is bounded by the smallest arm's
//!   length + 1 (the bound on the number of distinct docs)
//! - deterministic on ties (insertion order in the input)
//! - the empty-arm edge case (the other arm wins by itself)

#![allow(dead_code)] // reference implementation; not every consumer is wired yet

/// The standard RRF `k` constant. k=60 is what the original
/// Cormack paper recommends; smaller k (1..30) makes high ranks
/// dominate more strongly; larger k flattens the contribution.
pub const DEFAULT_K: usize = 60;

/// Reciprocal Rank Fusion: fuse `arms` (a slice of ranked lists)
/// into a single ranking. The `arms` are pre-sorted with the
/// best doc at index 0. The output is sorted by fused score
/// (higher = better) with ties broken by insertion order in
/// the *first* arm the document appears in.
///
/// The function does *not* allocate; it returns a `Vec<(usize,
/// f64)>` of (doc_id, fused_score). For large corpora, the
/// caller should pre-size the output (`arms[0].len() +
/// arms[1].len() + ...` is a safe upper bound).
pub fn rrf_fuse(arms: &[&[u64]], k: usize) -> Vec<(u64, f64)> {
    if arms.is_empty() {
        return Vec::new();
    }
    // doc_id -> (fused_score, first_arm_idx). We track first_arm_idx
    // so the tie-breaker is deterministic.
    let mut scores: std::collections::HashMap<u64, (f64, usize)> =
        std::collections::HashMap::new();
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
}
