//! Ranking over a saved index: BM25 per passage, plus a boost for passages where the query's words sit where the
//! query puts them (an exact phrase, or a long run of it) and for passages that hold every word close together.
//!
//! BM25 alone treats a query as a bag of words, which is the right call for "three rare words from somewhere in the
//! file" and the wrong one for a phrase: six consecutive words of a sentence also occur, scattered, in a hundred other
//! passages, and a bag of words cannot tell the passage that has the sentence from the ones that merely share its
//! vocabulary. Positions can.

use super::build::for_each_token;
use super::{read_positions, skip_varints, Reader, TermRec};
use crate::postings::{bm25_idf, bm25_tf_norm, Bm25Params};

/// How much the positional evidence adds to BM25.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Weights {
    /// Aligned-words boost, in units of the summed idf of the aligned words.
    pub align: f32,
    /// Proximity boost for passages holding every query word, in units of the summed idf of the words.
    pub prox: f32,
}

impl Weights {
    pub const DEFAULT: Weights = Weights {
        align: 2.0,
        prox: 2.0,
    };
    /// No positional evidence: plain BM25 (the control the tests rank against).
    #[cfg(test)]
    pub const BM25_ONLY: Weights = Weights {
        align: 0.0,
        prox: 0.0,
    };
}

/// Extra tokens between the query words at which the proximity boost has halved.
const PROX_HALF_GAP: f32 = 12.0;
/// Passages (best by BM25, among those holding at least two query words) whose positions are examined.
const TOP_CANDIDATES: usize = 256;
/// Cap on how many all-words passages are examined beyond the top ones.
const ALL_WORDS_CAP: usize = 1024;

struct QTerm {
    rec: TermRec,
    idf: f32,
    /// Positions of this word in the query.
    qpos: Vec<u32>,
    /// `(passage, term frequency)` for every passage holding the word.
    docs: Vec<(u32, u32)>,
}

/// The best `n` `(passage, score)` pairs for `query`, best first (ties by passage order).
pub(crate) fn search(r: &Reader<'_>, query: &str, n: usize) -> Result<Vec<(u32, f32)>, String> {
    search_weighted(r, query, n, Weights::DEFAULT)
}

pub(crate) fn search_weighted(
    r: &Reader<'_>,
    query: &str,
    n: usize,
    w: Weights,
) -> Result<Vec<(u32, f32)>, String> {
    // Distinct query words with the positions they have in the query.
    let mut words: Vec<(String, Vec<u32>)> = Vec::new();
    let mut pos = 0u32;
    for_each_token(query, &mut pos, |p, t| {
        match words.iter_mut().find(|(w, _)| w == t) {
            Some((_, ps)) => ps.push(p),
            None => words.push((t.to_string(), vec![p])),
        }
    });
    if words.is_empty() {
        return Err("query has no searchable term (need 2+ alphanumeric characters)".into());
    }
    if r.n_chunks == 0 || n == 0 {
        return Ok(Vec::new());
    }
    let n_docs = r.n_chunks as u32;
    let avgdl = (r.total_len as f32 / r.n_chunks as f32).max(1.0);
    let params = Bm25Params::default();

    // The words the folder contains.
    let mut terms: Vec<QTerm> = words
        .into_iter()
        .filter_map(|(w, qpos)| {
            r.term(&w).map(|rec| QTerm {
                idf: bm25_idf(rec.df as f32, n_docs),
                rec,
                qpos,
                docs: Vec::new(),
            })
        })
        .collect();

    let mut scores = vec![0f32; r.n_chunks];
    let mut count = vec![0u8; r.n_chunks];
    let mut touched: Vec<u32> = Vec::new();
    for q in &mut terms {
        q.docs = r.docs(&q.rec)?;
        for &(doc, tf) in &q.docs {
            let d = doc as usize;
            scores[d] += q.idf * bm25_tf_norm(tf as f32, r.chunk_len(d), avgdl, params);
            if count[d] == 0 {
                touched.push(doc);
            }
            count[d] = count[d].saturating_add(1);
        }
    }

    if terms.len() >= 2 {
        boost(r, &terms, &mut scores, &count, &touched, w)?;
    }

    let mut ranked: Vec<(u32, f32)> = touched.iter().map(|&d| (d, scores[d as usize])).collect();
    let cmp = |a: &(u32, f32), b: &(u32, f32)| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0));
    if ranked.len() > n {
        ranked.select_nth_unstable_by(n - 1, cmp);
        ranked.truncate(n);
    }
    ranked.sort_unstable_by(cmp);
    Ok(ranked)
}

/// Add the positional boosts to the passages worth examining.
fn boost(
    r: &Reader<'_>,
    terms: &[QTerm],
    scores: &mut [f32],
    count: &[u8],
    touched: &[u32],
    w: Weights,
) -> Result<(), String> {
    let all = terms.len().min(255) as u8;
    let mut multi: Vec<u32> = touched
        .iter()
        .copied()
        .filter(|&d| count[d as usize] >= 2)
        .collect();
    let by_score = |a: &u32, b: &u32| {
        scores[*b as usize]
            .total_cmp(&scores[*a as usize])
            .then(a.cmp(b))
    };
    // Passages with every word first: they are the only ones that can hold the whole phrase.
    let mut full: Vec<u32> = multi
        .iter()
        .copied()
        .filter(|&d| count[d as usize] == all)
        .collect();
    if full.len() > ALL_WORDS_CAP {
        full.select_nth_unstable_by(ALL_WORDS_CAP - 1, by_score);
        full.truncate(ALL_WORDS_CAP);
    }
    if multi.len() > TOP_CANDIDATES {
        multi.select_nth_unstable_by(TOP_CANDIDATES - 1, by_score);
        multi.truncate(TOP_CANDIDATES);
    }
    let mut cand = full;
    cand.extend(multi);
    cand.sort_unstable();
    cand.dedup();
    if cand.is_empty() {
        return Ok(());
    }
    let mut want = vec![false; scores.len()];
    for &d in &cand {
        want[d as usize] = true;
    }

    // Positions of every word in every candidate passage.
    let mut occ: Vec<Vec<(u32, Vec<u32>)>> = Vec::with_capacity(terms.len());
    for q in terms {
        let (region, mut i) = r.positions_from(&q.rec)?;
        let mut list = Vec::new();
        for &(doc, tf) in &q.docs {
            if want[doc as usize] {
                list.push((doc, read_positions(region, &mut i, tf)?));
            } else {
                skip_varints(region, &mut i, tf);
            }
        }
        occ.push(list);
    }

    let mut cursor = vec![0usize; terms.len()];
    let idf_sum: f32 = terms.iter().map(|q| q.idf).sum();
    for &d in &cand {
        let mut lists: Vec<(usize, &[u32])> = Vec::with_capacity(terms.len());
        for (j, list) in occ.iter().enumerate() {
            while cursor[j] < list.len() && list[cursor[j]].0 < d {
                cursor[j] += 1;
            }
            if let Some((doc, ps)) = list.get(cursor[j]) {
                if *doc == d {
                    lists.push((j, ps));
                }
            }
        }
        let mut add = w.align * aligned(terms, &lists);
        if lists.len() == terms.len() {
            add += w.prox * idf_sum * proximity(&lists);
        }
        scores[d as usize] += add;
    }
    Ok(())
}

/// The largest summed idf of query words sitting at their query offsets from each other in one place of the passage
/// (two or more words; one word aligned with itself is just BM25).
fn aligned(terms: &[QTerm], lists: &[(usize, &[u32])]) -> f32 {
    let mut diag: Vec<(i64, f32)> = Vec::new();
    for &(j, ps) in lists {
        for &qp in &terms[j].qpos {
            for &p in ps {
                diag.push((i64::from(p) - i64::from(qp), terms[j].idf));
            }
        }
    }
    diag.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let (mut best, mut i) = (0f32, 0usize);
    while i < diag.len() {
        let mut j = i;
        let mut sum = 0f32;
        while j < diag.len() && diag[j].0 == diag[i].0 {
            sum += diag[j].1;
            j += 1;
        }
        if j - i >= 2 && sum > best {
            best = sum;
        }
        i = j;
    }
    best
}

/// 1 when the passage holds every word with no token between them, falling towards 0 as the shortest stretch that
/// holds one occurrence of each word grows: `1 / (1 + extra / PROX_HALF_GAP)` for `extra` surplus tokens.
fn proximity(lists: &[(usize, &[u32])]) -> f32 {
    let k = lists.len();
    let mut merged: Vec<(u32, usize)> = Vec::new();
    for (idx, (_, ps)) in lists.iter().enumerate() {
        merged.extend(ps.iter().map(|&p| (p, idx)));
    }
    merged.sort_unstable();
    let mut have = vec![0u32; k];
    let (mut covered, mut lo, mut best) = (0usize, 0usize, u32::MAX);
    for hi in 0..merged.len() {
        let w = merged[hi].1;
        if have[w] == 0 {
            covered += 1;
        }
        have[w] += 1;
        while covered == k {
            best = best.min(merged[hi].0 - merged[lo].0 + 1);
            let l = merged[lo].1;
            have[l] -= 1;
            if have[l] == 0 {
                covered -= 1;
            }
            lo += 1;
        }
    }
    if best == u32::MAX {
        return 0.0;
    }
    let extra = best.saturating_sub(k as u32) as f32;
    1.0 / (1.0 + extra / PROX_HALF_GAP)
}
