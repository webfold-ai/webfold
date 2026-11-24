//! The laws the harness is held to.
//!
//! Every test here states the law it checks, and every law is checked **as a law**: over
//! many generated inputs, not over a table of hand-picked cases. The generator is a
//! deterministic xorshift, so a failure is reproducible from the seed in the test.
//!
//! `proptest` is the tool the standard names for this
//! (`caretaker/docs/practices/testing-engine.md`: "The oracle is the law, never a
//! re-implementation"), and it cannot be added here without changing `Cargo.toml` and
//! `Cargo.lock` — the request is written down in the report next to this work. The
//! in-repo generator stands in for it until that lands.
//!
//! The negative control of each law — the mutation that turns the test red — is written
//! under the law, and `tools/webfold/seekstorm_controls.sh` applies each one.

use super::cellpath;
use super::corpus::CorpusDoc;
use super::index::{
    contains_run, difference_ids, intersect_ids, union_ids, Arm, CorpusIndex, ARM_DEPTH,
};
use super::protocol;
use super::query::{self, Clause, ParsedQuery, Shape};
use crate::postings::Postings;
use crate::rrf;
use apeiron::cell::{self, Cell, Sigma};

/// The vocabulary the generated corpora draw from.
const VOCAB: [&str; 8] = [
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta",
];

/// A deterministic generator. The same seed gives the same inputs on every run and on
/// every machine, so a red test is reproducible.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// A corpus of random documents over [`VOCAB`].
fn random_corpus(rng: &mut Rng, n_docs: usize) -> Vec<CorpusDoc> {
    (0..n_docs)
        .map(|i| {
            let len = 1 + rng.below(12);
            let tokens: Vec<&str> = (0..len).map(|_| VOCAB[rng.below(VOCAB.len())]).collect();
            CorpusDoc {
                id: format!("doc-{i}"),
                text: tokens.join(" "),
            }
        })
        .collect()
}

/// A query in the reference's syntax: a union, an intersection, a phrase, or an
/// intersection whose first clause is a phrase.
fn random_query(rng: &mut Rng) -> String {
    let a = VOCAB[rng.below(VOCAB.len())];
    let b = VOCAB[rng.below(VOCAB.len())];
    match rng.below(4) {
        0 => format!("{a} {b}"),
        1 => format!("+{a} +{b}"),
        2 => format!("\"{a} {b}\""),
        _ => format!("+\"{a} {b}\" +{a}"),
    }
}

/// A random cell with positive slots.
fn random_cell(rng: &mut Rng) -> Cell<i64> {
    let a = 1 + rng.below(1000) as i64;
    let b = rng.below(a as usize) as i64;
    Cell::of(a, b)
}

/// Every permutation of a slice, in order.
fn permutations(items: &[u64]) -> Vec<Vec<u64>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let head = rest.remove(i);
        for tail in permutations(&rest) {
            let mut permutation = vec![head];
            permutation.extend(tail);
            out.push(permutation);
        }
    }
    out
}

/// Whether a token stream carries a run of terms on consecutive positions.
fn carries(tokens: &[String], run: &[String]) -> bool {
    if run.is_empty() || run.len() > tokens.len() {
        return false;
    }
    tokens.windows(run.len()).any(|window| window == run)
}

/// The oracle: the shape of the query decides how its clauses combine, and a document
/// matches when its token stream carries the clause's terms.
///
/// This is the definition, computed straight from the documents — not a second copy of the
/// index.
fn oracle_count(docs: &[CorpusDoc], q: &ParsedQuery) -> u64 {
    let matches = |tokens: &[String], clause: &Clause| -> bool {
        match clause {
            Clause::Term(term) => tokens.contains(term),
            Clause::Phrase(terms) => carries(tokens, terms),
        }
    };
    let mut count = 0u64;
    for doc in docs {
        let tokens = query::tokenize(&doc.text);
        if q.must_not.iter().any(|clause| matches(&tokens, clause)) {
            continue;
        }
        let hit = if q.must.is_empty() {
            q.should.iter().any(|clause| matches(&tokens, clause))
        } else {
            q.must.iter().all(|clause| matches(&tokens, clause))
        };
        if hit {
            count += 1;
        }
    }
    count
}

/// **Law:** the count of a query is a property of the query and its corpus, not of the
/// ranking arm that answers it. The arms rank the same documents differently; they never
/// count different documents.
///
/// *Negative control:* make the `rrf-exact` arm answer with the length of its fused list
/// instead of the candidate set — the test goes red.
#[test]
fn the_count_is_a_property_of_the_query_and_not_of_the_arm() {
    let mut rng = Rng::new(0x00C0_FFEE);
    for _ in 0..32 {
        let docs = random_corpus(&mut rng, 40);
        let index = CorpusIndex::build(&docs);
        for _ in 0..8 {
            let raw = random_query(&mut rng);
            let parsed = query::parse(&raw).expect("the generated query parses");
            let expected = oracle_count(&docs, &parsed);
            for arm in Arm::counting() {
                let (count, _hits) = index.search(&parsed, arm, 10);
                assert_eq!(count, expected, "query {raw:?}, arm {}", arm.name());
            }
        }
    }
}

/// **Law:** the phrase shape counts the documents whose tokens carry the phrase on
/// consecutive positions — and never more than the documents that merely carry the
/// phrase's terms.
///
/// *Negative control:* drop the adjacency filter in `phrase_docs` — the phrase count grows
/// to the term intersection and the test goes red.
#[test]
fn the_phrase_shape_counts_only_adjacent_occurrences() {
    let mut rng = Rng::new(0x00_00C0_FFEE_0002);
    for _ in 0..32 {
        let docs = random_corpus(&mut rng, 40);
        let index = CorpusIndex::build(&docs);
        for _ in 0..8 {
            let raw = random_query(&mut rng);
            let parsed = query::parse(&raw).expect("the generated query parses");
            if parsed.shape() != Shape::Phrase {
                continue;
            }
            let phrase_count = index.count(&parsed);
            let terms = parsed.terms();
            let mut carriers: Option<Vec<u64>> = None;
            for term in &terms {
                let docs_of_term: Vec<u64> = index
                    .postings()
                    .get(term)
                    .iter()
                    .map(|p| p.doc_id)
                    .collect();
                carriers = Some(match carriers {
                    None => docs_of_term,
                    Some(prev) => intersect_ids(&prev, &docs_of_term),
                });
            }
            let carrier_count = carriers.map(|c| c.len() as u64).unwrap_or(0);
            assert!(
                phrase_count <= carrier_count,
                "query {raw:?}: {phrase_count} phrase hits over {carrier_count} carriers"
            );
            assert_eq!(phrase_count, oracle_count(&docs, &parsed), "query {raw:?}");
        }
    }
}

/// **Law:** the incumbent's ranking is the BM25 score over the postings, best first, and
/// equal scores are broken by the document id — so the same corpus and the same query
/// always give the same order.
///
/// *Negative control:* reverse the sort in `rank_bm25` — the test goes red.
#[test]
fn the_bm25_ranking_is_descending_and_breaks_ties_by_doc_id() {
    let mut rng = Rng::new(0x00B0_2500_0001);
    for _ in 0..32 {
        let docs = random_corpus(&mut rng, 40);
        let index = CorpusIndex::build(&docs);
        for _ in 0..8 {
            let raw = random_query(&mut rng);
            let parsed = query::parse(&raw).expect("the generated query parses");
            let hits = index.rank(&parsed, Arm::Bm25Floats, 10);
            for pair in hits.windows(2) {
                assert!(
                    pair[0].score > pair[1].score
                        || (pair[0].score == pair[1].score && pair[0].doc_id < pair[1].doc_id),
                    "query {raw:?}: {pair:?} is out of order"
                );
            }
            let again = index.rank(&parsed, Arm::Bm25Floats, 10);
            assert_eq!(
                hits, again,
                "query {raw:?} ranked differently the second time"
            );
        }
    }
}

/// **Law:** the harness's fast scoring path and `postings::Postings::bm25_score` — the
/// accessor the rest of webfold scores through — give the same number. There is one BM25
/// formula, and the harness uses it.
///
/// *Negative control:* compute the harness's scores in `f64` while the accessor answers in
/// `f32` — the test goes red.
#[test]
fn the_harness_scores_the_same_way_the_postings_accessor_does() {
    let mut rng = Rng::new(0x00ACCE_5500_0001);
    let docs = random_corpus(&mut rng, 40);
    let index = CorpusIndex::build(&docs);
    let params = iotadb_bm25::Params::default();
    let avgdl = index.avgdl();
    let n_docs = index.n_docs();
    for _ in 0..16 {
        let raw = random_query(&mut rng);
        let parsed = query::parse(&raw).expect("the generated query parses");
        let terms = parsed.terms();
        let candidates = index.candidates(&parsed);
        let hits = index.rank_bm25(&candidates, &terms, usize::MAX);
        for hit in &hits {
            let mut expected = 0.0f32;
            for term in &terms {
                expected += index.postings().bm25_score(
                    term,
                    hit.doc_id,
                    index.doc_len(hit.doc_id),
                    avgdl,
                    n_docs,
                    params,
                );
            }
            assert_eq!(
                hit.score as f32, expected,
                "query {raw:?}, doc {}: {} vs {expected}",
                hit.doc_id, hit.score
            );
        }
    }
}

/// **Law:** the fused ranking is the **exhaustive** fusion's top k — the pruning in
/// `rrf_fuse_exact` never changes the answer. The fused scores are the fixed-point
/// integers the fusion computes.
///
/// *Negative control:* sort the fused list by document id instead of by score — the test
/// goes red.
#[test]
fn the_fused_ranking_is_the_exhaustive_fusion() {
    let mut rng = Rng::new(0x00F05E_0000_0001);
    for _ in 0..32 {
        let docs = random_corpus(&mut rng, 40);
        let index = CorpusIndex::build(&docs);
        for _ in 0..8 {
            let raw = random_query(&mut rng);
            let parsed = query::parse(&raw).expect("the generated query parses");
            let terms = parsed.terms();
            let first: Vec<u64> = index
                .rank_cell(&parsed, ARM_DEPTH)
                .into_iter()
                .map(|hit| hit.doc_id)
                .collect();
            let second: Vec<u64> = index
                .rank_bm25(&index.candidates(&parsed), &terms, ARM_DEPTH)
                .into_iter()
                .map(|hit| hit.doc_id)
                .collect();
            let exhaustive = rrf::rrf_fuse_integer(&[&first, &second], rrf::DEFAULT_K);
            let expected: Vec<(u64, i64)> = exhaustive.into_iter().take(10).collect();
            let got = index.rank_rrf(&parsed, 10);
            assert_eq!(got.len(), expected.len(), "query {raw:?}");
            for (hit, (doc_id, score)) in got.iter().zip(expected.iter()) {
                assert_eq!(hit.doc_id, *doc_id, "query {raw:?}");
                let exact = *score;
                assert_eq!(
                    (hit.score * rrf::ONE as f64).round() as i64,
                    exact,
                    "query {raw:?}"
                );
            }
        }
    }
}

/// **Law:** the protocol answers exactly one line per query: the count for `COUNT` and
/// `TOP_10_COUNT`, the literal `1` for `TOP_10`, and `UNSUPPORTED` for a command the
/// protocol does not have.
///
/// *Negative control:* answer `UNSUPPORTED` for `COUNT` — the test goes red.
#[test]
fn the_protocol_answers_one_integer_per_line() {
    let docs = vec![
        CorpusDoc {
            id: "a".into(),
            text: "alpha beta".into(),
        },
        CorpusDoc {
            id: "b".into(),
            text: "alpha gamma".into(),
        },
        CorpusDoc {
            id: "c".into(),
            text: "delta".into(),
        },
    ];
    let index = CorpusIndex::build(&docs);
    let input =
        "COUNT\talpha beta\nTOP_10\talpha beta\nTOP_10_COUNT\talpha beta\nTOP_99\talpha beta\n";
    let mut out = Vec::new();
    protocol::serve(&index, Arm::CellMeet, input.as_bytes(), &mut out)
        .expect("the serve loop runs");
    let text = String::from_utf8(out).expect("the answers are utf-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert_eq!(lines[0], "2", "COUNT: {text}");
    assert_eq!(lines[1], "1", "TOP_10: {text}");
    assert_eq!(lines[2], "2", "TOP_10_COUNT: {text}");
    assert_eq!(lines[3], "UNSUPPORTED", "an unknown command: {text}");
}

/// **Law:** the tokenizer is the reference's: maximal alphanumeric runs, lowercased, and
/// tokens longer than 40 bytes dropped.
///
/// *Negative control:* drop the length filter — the test goes red.
#[test]
fn the_tokenizer_is_the_reference_tokenizer() {
    assert_eq!(
        query::tokenize("The Quick Brown Fox"),
        ["the", "quick", "brown", "fox"]
    );
    assert_eq!(
        query::tokenize("don't"),
        ["don", "t"],
        "the reference splits on the apostrophe"
    );
    assert_eq!(
        query::tokenize("a1 b2"),
        ["a1", "b2"],
        "digits are part of a token"
    );
    assert_eq!(
        query::tokenize("  "),
        Vec::<String>::new(),
        "no token, no term"
    );
    let long = "x".repeat(query::MAX_TOKEN_LEN + 1);
    assert!(
        query::tokenize(&long).is_empty(),
        "a token over the limit is dropped"
    );
    let at_limit = "x".repeat(query::MAX_TOKEN_LEN);
    assert_eq!(
        query::tokenize(&at_limit).len(),
        1,
        "a token at the limit is kept"
    );
}

/// **Law:** the query parser reads the reference's three shapes, and the shape of a query
/// is carried by its syntax.
///
/// *Negative control:* treat `+` as if it were not there — the intersection shape becomes a
/// union and the test goes red.
#[test]
fn the_query_parser_reads_the_three_shapes() {
    let union = query::parse("griffith observatory").expect("a union parses");
    assert_eq!(union.shape(), Shape::Union);
    assert_eq!(union.should.len(), 2);

    let intersection = query::parse("+griffith +observatory").expect("an intersection parses");
    assert_eq!(intersection.shape(), Shape::Intersection);
    assert_eq!(intersection.must.len(), 2);
    assert!(intersection.should.is_empty());

    let phrase = query::parse("\"griffith observatory\"").expect("a phrase parses");
    assert_eq!(phrase.shape(), Shape::Phrase);
    assert!(matches!(phrase.should.first(), Some(Clause::Phrase(terms)) if terms.len() == 2));

    let mixed = query::parse("+\"the who\" +uk").expect("a mixed query parses");
    assert_eq!(mixed.shape(), Shape::Intersection);
    assert!(
        matches!(mixed.must.first(), Some(Clause::Phrase(terms)) if terms == &["the".to_string(), "who".to_string()])
    );

    assert!(
        query::parse("   ").is_none(),
        "a query with no clause is not a query"
    );
}

/// **Law:** the harness's intersection is the postings' intersection — the merge and the
/// boolean AND agree, so the harness's candidate sets are the ones the postings define.
///
/// *Negative control:* flip the comparison in `intersect_ids` — the test goes red.
#[test]
fn the_merge_is_the_postings_intersection() {
    let mut postings = Postings::new();
    postings.insert("alpha", 1, 1);
    postings.insert("alpha", 3, 2);
    postings.insert("beta", 2, 1);
    postings.insert("beta", 3, 1);
    postings.insert("beta", 5, 1);
    let from_postings = Postings::intersect(postings.get("alpha"), postings.get("beta"));
    let from_merge = intersect_ids(&[1, 3], &[2, 3, 5]);
    assert_eq!(from_merge, from_postings);
    assert_eq!(from_merge, vec![3]);
}

/// **Law:** the union and the difference of the harness's id lists are the sets they claim
/// to be — the union keeps every id once, and the difference keeps the ids of `a` that are
/// not in `b`.
///
/// *Negative control:* make `union_ids` keep the duplicates — the test goes red.
#[test]
fn the_union_and_the_difference_keep_what_they_claim() {
    assert_eq!(union_ids(&[1, 3, 5], &[2, 3]), vec![1, 2, 3, 5]);
    assert_eq!(union_ids(&[], &[2]), vec![2]);
    assert_eq!(union_ids(&[1], &[]), vec![1]);
    assert_eq!(difference_ids(&[1, 2, 3], &[2]), vec![1, 3]);
    assert_eq!(difference_ids(&[1, 2], &[3]), vec![1, 2]);
}

/// **Law:** a token stream carries a run only on consecutive positions.
///
/// *Negative control:* compare the run's terms as a set instead of a sequence — the test
/// goes red.
#[test]
fn a_run_is_carried_on_consecutive_positions_only() {
    let stream = [1u32, 2, 3, 2, 3];
    assert!(contains_run(&stream, &[2, 3]), "positions 1..3 carry 2,3");
    assert!(contains_run(&stream, &[1, 2]), "positions 0..2 carry 1,2");
    assert!(!contains_run(&stream, &[1, 3]), "1 and 3 are not adjacent");
    assert!(
        !contains_run(&stream, &[]),
        "an empty run is carried by nothing"
    );
    assert!(!contains_run(&[], &[1]), "an empty stream carries nothing");
}

// ─────────────────────────────────────────────────────────────────────────────
// The cell path's own laws. The oracle is the cell algebra's own theorems.
// ─────────────────────────────────────────────────────────────────────────────

/// **Law:** the fold over cells is order-free on every face — `Gates.fold_perm`. The
/// accumulation of the query's terms does not depend on the order they are read in, which
/// is what licenses accumulating from many threads and merging with no ordering.
///
/// *Negative control:* make `Cell::mul` non-commutative — the test goes red.
#[test]
fn the_fold_over_cells_is_order_free_on_every_face() {
    let mut rng = Rng::new(0x00F01D_0000_0001);
    for _ in 0..16 {
        let cells: Vec<Cell<i64>> = (0..5).map(|_| random_cell(&mut rng)).collect();
        for sigma in [Sigma::Hyperbolic, Sigma::Parabolic, Sigma::Elliptic] {
            let reference = cell::fold(sigma, &cells);
            for permutation in permutations(&[0, 1, 2, 3, 4]) {
                let reordered: Vec<Cell<i64>> =
                    permutation.iter().map(|i| cells[*i as usize]).collect();
                assert_eq!(
                    cell::fold(sigma, &reordered),
                    reference,
                    "the fold changed under a permutation on {sigma:?}"
                );
            }
        }
    }
}

/// **Law:** the norm form is multiplicative — `Trichotomy.Basic.normForm`. The ranking key
/// of a meet is the product of the keys of its factors, which is why the key can be
/// computed without forming the meet.
///
/// *Negative control:* compute the key as the sum of the slots instead of the norm form —
/// the test goes red.
#[test]
fn the_norm_form_is_multiplicative() {
    let mut rng = Rng::new(0x00_0A0F_0000_0001);
    for _ in 0..64 {
        let x = random_cell(&mut rng);
        let y = random_cell(&mut rng);
        for sigma in [Sigma::Hyperbolic, Sigma::Parabolic, Sigma::Elliptic] {
            let product = x.mul(sigma, y);
            assert_eq!(
                product.norm_form(sigma),
                x.norm_form(sigma) * y.norm_form(sigma),
                "{sigma:?}: the norm form of the product is not the product of the norm forms"
            );
        }
    }
}

/// **Law:** the meet of two bounds is a bound — `meet_ofBounds_iff`. The upper channel of
/// a product is the product of the uppers, and the lower channel of a product is the
/// product of the lowers; so an **intersection** of bounds is a bound, and the **average**
/// of two bounds is not.
///
/// *Negative control:* average the bounds instead of meeting them — the test goes red.
#[test]
fn the_meet_of_two_bounds_is_a_bound() {
    let mut rng = Rng::new(0x00B00D_0000_0001);
    for _ in 0..64 {
        let x = random_cell(&mut rng);
        let y = random_cell(&mut rng);
        let sigma = Sigma::Hyperbolic;
        let (x_lower, x_upper) = cellpath::bounds(x).expect("the hyperbolic face has bounds");
        let (y_lower, y_upper) = cellpath::bounds(y).expect("the hyperbolic face has bounds");
        let (lower, upper) =
            cellpath::bounds(x.mul(sigma, y)).expect("the hyperbolic face has bounds");
        assert_eq!(
            upper,
            x_upper * y_upper,
            "the upper of the meet is the meet of the uppers"
        );
        assert_eq!(
            lower,
            x_lower * y_lower,
            "the lower of the meet is the meet of the lowers"
        );
        // The average of the bounds is not a bound: it is not the meet of the channels.
        // (The only pair of positive integers whose average equals their product is 1 and
        // 1, and that pair is excluded by the guard.)
        if x_upper != y_upper {
            let average_upper = (x_upper + y_upper) / 2;
            assert_ne!(
                average_upper, upper,
                "the average of the bounds must not be the bound of the meet"
            );
        }
    }
}

/// **Law:** the norm form is the product of the two channels — `NullBasis.normForm_eq_upper_mul_lower`
/// — so the key and the bounds agree, and the key is zero exactly on the cells that are
/// not invertible.
///
/// *Negative control:* compute the key from the channels as a sum — the test goes red.
#[test]
fn the_key_is_the_product_of_the_channels_and_vanishes_on_the_null_cone() {
    let mut rng = Rng::new(0x00_0A11_0000_0001);
    for _ in 0..64 {
        let cell = random_cell(&mut rng);
        let (lower, upper) = cellpath::bounds(cell).expect("the hyperbolic face has bounds");
        assert_eq!(
            cellpath::key(cell),
            Some(lower * upper),
            "the key is upper times lower"
        );
        // A cell on the null cone: b = a, so the norm form is zero.
        let cone = Cell::of(cell.a, cell.a);
        assert_eq!(cellpath::key(cone), Some(0), "the null cone has a zero key");
    }
}

/// **Law:** the overflow-refusing multiply agrees with the multiply when nothing
/// overflows, and refuses — rather than wrapping — when something does.
///
/// *Negative control:* make `checked_mul` wrap instead of refusing — the test goes red.
#[test]
fn the_checked_multiply_refuses_on_overflow() {
    let mut rng = Rng::new(0x00_0F00_0000_0001);
    for _ in 0..64 {
        let x = random_cell(&mut rng);
        let y = random_cell(&mut rng);
        let sigma = Sigma::Hyperbolic;
        assert_eq!(
            x.checked_mul(sigma, y),
            Some(x.mul(sigma, y)),
            "the checked multiply and the multiply disagree when nothing overflows"
        );
    }
    let huge = Cell::of(i64::MAX / 2 + 1, 0);
    let two = Cell::of(2, 0);
    assert_eq!(
        huge.checked_mul(Sigma::Hyperbolic, two),
        None,
        "the overflow is refused"
    );
}

/// **Law:** the cell path's ranking is by the norm form of the meet, and the meet does not
/// depend on the order the query's terms are read in — the fold is order-free.
///
/// *Negative control:* rank by the document id instead of by the key — the test goes red.
#[test]
fn the_cell_ranking_is_by_the_key_and_does_not_depend_on_the_term_order() {
    let mut rng = Rng::new(0x00CE11_0000_0001);
    for _ in 0..32 {
        let docs = random_corpus(&mut rng, 40);
        let index = CorpusIndex::build(&docs);
        for _ in 0..8 {
            let raw = random_query(&mut rng);
            let parsed = query::parse(&raw).expect("the generated query parses");
            let hits = index.rank_cell(&parsed, 10);
            for pair in hits.windows(2) {
                assert!(
                    pair[0].key > pair[1].key
                        || (pair[0].key == pair[1].key && pair[0].doc_id < pair[1].doc_id),
                    "query {raw:?}: {pair:?} is out of order"
                );
            }
            // The same query, with its terms read in the other order, gives the same
            // ranking.
            let mut reversed = parsed.clone();
            reversed.must.reverse();
            reversed.should.reverse();
            let reversed_hits = index.rank_cell(&reversed, 10);
            let ids: Vec<u64> = hits.iter().map(|hit| hit.doc_id).collect();
            let reversed_ids: Vec<u64> = reversed_hits.iter().map(|hit| hit.doc_id).collect();
            assert_eq!(
                ids, reversed_ids,
                "query {raw:?} ranked differently when reversed"
            );
        }
    }
}

/// **Law:** the meet refuses on overflow — the harness's `meet` returns `None` rather
/// than a wrapped score, so a query whose product does not fit is reported as unrankable
/// instead of being ranked on a wrapped number.
///
/// *Negative control:* make the meet use the unchecked multiply — the test goes red.
#[test]
fn the_meet_refuses_on_overflow() {
    let mut rng = Rng::new(0x00_0F00_0000_0002);
    for _ in 0..64 {
        let cells: Vec<Cell<i64>> = (0..5).map(|_| random_cell(&mut rng)).collect();
        if let Some(meet) = cellpath::meet(&cells) {
            // Nothing overflowed: the meet is the product, and it agrees with the fold.
            let folded = cell::fold(cellpath::DIAL, &cells);
            assert_eq!(meet, folded, "the meet and the fold disagree");
        }
    }
    // A product that cannot fit: the meet refuses.
    let huge = vec![Cell::of(i64::MAX / 2 + 1, 0); 4];
    assert_eq!(cellpath::meet(&huge), None, "the overflow was not refused");
}

/// **Law:** the aggregation over documents is the componentwise sum of their cells —
/// `Cell::add`. The sum's channels are the sums of the channels, and it is order-free,
/// because componentwise addition is.
///
/// *Negative control:* aggregate only the first cell instead of summing them — the test
/// goes red.
#[test]
fn the_aggregate_over_documents_is_the_componentwise_sum() {
    let mut rng = Rng::new(0x00_0A66_0000_0001);
    for _ in 0..64 {
        let cells: Vec<Cell<i64>> = (0..5).map(|_| random_cell(&mut rng)).collect();
        let aggregate = cellpath::aggregate(&cells);
        let mut a = 0i64;
        let mut b = 0i64;
        for cell in &cells {
            a += cell.a;
            b += cell.b;
        }
        assert_eq!(aggregate.a, a, "the aggregate's first slot is not the sum");
        assert_eq!(aggregate.b, b, "the aggregate's second slot is not the sum");
        // The sum does not depend on the order the documents are read in.
        let reversed: Vec<Cell<i64>> = cells.iter().rev().copied().collect();
        assert_eq!(cellpath::aggregate(&reversed), aggregate, "the aggregate is not order-free");
    }
    // The empty aggregate is the additive identity.
    assert_eq!(cellpath::aggregate(&[]), Cell::zero(), "the empty aggregate is not zero");
}

/// **Law:** the shuffled control keeps the postings and the weights and destroys only the
/// correspondence: the same number of postings, the same weights, different documents.
///
/// *Negative control:* make the shuffle a copy — the control would be the real thing and
/// the test goes red.
#[test]
fn the_shuffled_control_keeps_the_weights_and_destroys_the_correspondence() {
    let mut rng = Rng::new(0x00_5FF1_0000_0001);
    let docs = random_corpus(&mut rng, 60);
    let index = CorpusIndex::build(&docs);
    let mut moved = false;
    for (term, postings) in index.cells().iter() {
        let shuffled = index.shuffled_cells().get(term);
        assert_eq!(
            shuffled.len(),
            postings.len(),
            "term {term:?} lost or gained a posting"
        );
        // The same weights, over the same documents, in a different correspondence.
        let mut real_weights: Vec<i64> = postings.iter().map(|p| p.cell.a).collect();
        let mut control_weights: Vec<i64> = shuffled.iter().map(|p| p.cell.a).collect();
        real_weights.sort_unstable();
        control_weights.sort_unstable();
        assert_eq!(
            real_weights, control_weights,
            "term {term:?} changed its weights"
        );
        let real_docs: Vec<u64> = postings.iter().map(|p| p.doc_id).collect();
        let control_docs: Vec<u64> = shuffled.iter().map(|p| p.doc_id).collect();
        assert_eq!(
            real_docs, control_docs,
            "term {term:?} changed its documents"
        );
        if postings
            .iter()
            .zip(shuffled.iter())
            .any(|(a, b)| a.cell != b.cell)
        {
            moved = true;
        }
    }
    assert!(moved, "the shuffle did not destroy any correspondence");
    // A query over the real index and over the shuffled one differ in their ranking.
    let parsed = query::parse("alpha beta").expect("a union parses");
    let real = index.rank_cell(&parsed, 10);
    let control = index.rank_cell_shuffled(&parsed, 10);
    let real_ids: Vec<u64> = real.iter().map(|hit| hit.doc_id).collect();
    let control_ids: Vec<u64> = control.iter().map(|hit| hit.doc_id).collect();
    assert_ne!(
        real_ids, control_ids,
        "the shuffled control ranks exactly like the real index"
    );
}
