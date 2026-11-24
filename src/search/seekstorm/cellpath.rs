//! The cell path: the arm under test.
//!
//! The index's algebra is the **interval cell** (`apeiron::cell::Cell<R>`), not a float
//! score. A cell is `a + b*x` on `R[x]/(x^2 - sigma)` for a dial `sigma`; the hyperbolic
//! face is the one with two channels, so it is the one with bounds.
//!
//! | what | how | the law |
//! |---|---|---|
//! | a term's contribution to a document | a **cell** stored in the postings | `Cell::new` |
//! | the query's terms combined | the **meet**, `Cell::mul` | `Trichotomy.Basic.mul` — commutative and associative on every face, so the fold over the terms is order-free (`Gates.fold_perm`, `cell::fold`) |
//! | the ranking key | `Cell::norm_form` (`a^2 - sigma b^2`) | `Trichotomy.Basic.normForm` — multiplicative, so it is zero exactly on the non-invertible cells |
//! | the bounds on a score | `Cell::upper` / `Cell::lower` | hyperbolic only; the meet of two bounds is a bound (`meet_ofBounds_iff`), and the **average** of two bounds is not |
//! | the aggregation over documents | `Cell::add` (componentwise) | the sum of the cells |
//!
//! # Why the weights are fixed point
//!
//! A cell is an integer pair, so a float score has to be quantised to enter it. The
//! weights are the incumbent's per-term weights — the same `idf` and the same `tf`
//! normalisation `iotadb_bm25` computes — scaled by [`WEIGHT_SCALE`] and rounded. The two
//! arms therefore differ in exactly one thing: **how the per-term contributions are
//! combined** (the incumbent sums them, the cell path meets them).
//!
//! # The reach
//!
//! The meet is a product, so its magnitude grows with the number of terms, and the
//! ranking key is the norm form of the meet — a square of that magnitude. Both are
//! inside `i64` only for a bounded number of terms. The harness scales every term of a
//! query by the same power of two ([`query_shifts`]) so the product and its key stay
//! representable; the scale is common to all the candidates of a query, so it cannot
//! change the order. `Cell::checked_mul` refuses rather than wrapping, and the harness
//! reports what it could not rank.

use std::collections::BTreeMap;

use crate::postings::Postings;
use apeiron::cell::{Cell, Sigma};

/// The dial: the hyperbolic face. Two channels, so the bounds exist and the discard is
/// available (`Projection.discards_iff_disc_pos`).
pub const DIAL: Sigma = Sigma::Hyperbolic;

/// The scale of the fixed-point weight: a weight is multiplied by this and rounded.
pub const WEIGHT_SCALE: i64 = 1 << 4;

/// The largest the ranking key is allowed to be, in bits. The key is the norm form of the
/// meet, which is the square of the meet's magnitude, so the magnitude is held to half
/// this.
const KEY_BITS: u32 = 60;

/// One posting of the cell path: the term's contribution to one document, as a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPosting {
    /// The document.
    pub doc_id: u64,
    /// The term's contribution to that document.
    pub cell: Cell<i64>,
}

/// The postings of the cell path: term → the term's contribution to each document.
#[derive(Debug, Default, Clone)]
pub struct CellPostings {
    map: BTreeMap<String, Vec<CellPosting>>,
}

impl CellPostings {
    /// An empty set of postings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The postings of one term, in `doc_id` order.
    #[must_use]
    pub fn get(&self, term: &str) -> &[CellPosting] {
        self.map.get(term).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Every term and its postings, in term order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[CellPosting])> {
        self.map
            .iter()
            .map(|(term, postings)| (term.as_str(), postings.as_slice()))
    }

    /// Add one posting. The postings of a term are kept in `doc_id` order.
    pub fn insert(&mut self, term: &str, doc_id: u64, cell: Cell<i64>) {
        let entry = self.map.entry(term.to_string()).or_default();
        match entry.binary_search_by_key(&doc_id, |p| p.doc_id) {
            Ok(idx) => entry[idx] = CellPosting { doc_id, cell },
            Err(idx) => entry.insert(idx, CellPosting { doc_id, cell }),
        }
    }

    /// The number of distinct terms.
    #[must_use]
    pub fn terms(&self) -> usize {
        self.map.len()
    }

    /// The number of postings.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.values().map(Vec::len).sum()
    }

    /// True when there are no postings.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// The weight of a posting: the incumbent's per-term contribution, in fixed point.
///
/// The incumbent's formula is the one: `iotadb_bm25::idf` and `iotadb_bm25::tf_norm`.
#[must_use]
pub fn weight(idf: f64, tf_norm: f64) -> i64 {
    let scaled = idf * tf_norm * WEIGHT_SCALE as f64;
    if scaled <= 0.0 {
        0
    } else {
        scaled.round() as i64
    }
}

/// The cell of a posting: the weight, and the document's length spread.
///
/// The second slot is the length normalisation's uncertainty: `b` is the weight scaled by
/// the document's relative distance from the corpus mean length. It is strictly below the
/// weight, so the cell is not on the null cone and its norm form is positive — which is
/// what makes it rankable at all (`normForm` is zero exactly on the non-invertible
/// cells).
#[must_use]
pub fn cell_of(weight: i64, spread_num: i64, spread_den: i64) -> Cell<i64> {
    if weight <= 0 || spread_den <= 0 {
        return Cell::zero();
    }
    let spread = (weight.saturating_mul(spread_num) / spread_den).min(weight.saturating_sub(1));
    Cell::of(weight, spread.max(0))
}

/// Build the cell postings from the float postings: the same weights, carried as cells.
///
/// The document frequency is only known once the corpus is indexed, so this is the second
/// pass of the build.
#[must_use]
pub fn build(
    postings: &Postings,
    doc_len: &[u32],
    avgdl: f32,
    n_docs: u32,
    params: iotadb_bm25::Params,
) -> CellPostings {
    let mut out = CellPostings::new();
    let avgdl_i64 = (avgdl as i64).max(1);
    for (term, plist) in postings.iter() {
        let df = plist.len() as f64;
        let idf = iotadb_bm25::idf(df, n_docs as f64);
        for posting in plist {
            let len = doc_len.get(posting.doc_id as usize).copied().unwrap_or(0) as i64;
            let tf_norm =
                iotadb_bm25::tf_norm(posting.term_freq as f64, len as f64, avgdl as f64, params);
            let w = weight(idf, tf_norm);
            let spread_num = (len - avgdl_i64).abs();
            let spread_den = len + avgdl_i64;
            out.insert(term, posting.doc_id, cell_of(w, spread_num, spread_den));
        }
    }
    out
}

/// The meet of the cells: the query's terms combined.
///
/// `Cell::checked_mul` refuses on `i64` overflow rather than wrapping, so a score that
/// does not fit is `None` and the harness says so instead of ranking on a wrapped number.
#[must_use]
pub fn meet(cells: &[Cell<i64>]) -> Option<Cell<i64>> {
    let mut acc = Cell::one();
    for cell in cells {
        acc = acc.checked_mul(DIAL, *cell)?;
    }
    Some(acc)
}

/// The ranking key: the norm form of the score cell, `a^2 - sigma b^2`.
///
/// This is `Cell::norm_form` with the overflow refused, so a key that does not fit is
/// `None` rather than a wrapped number.
#[must_use]
pub fn key(cell: Cell<i64>) -> Option<i64> {
    let a = cell.a.checked_mul(cell.a)?;
    let b = cell.b.checked_mul(cell.b)?;
    a.checked_sub(b)
}

/// The bounds on a score: the cell's lower and upper channels.
///
/// Hyperbolic only — on the other two faces the channels do not exist and the accessor
/// returns `None` (`Channels.no_channel_of_disc_neg`, `channel_iff_fst_of_disc_zero`).
#[must_use]
pub fn bounds(cell: Cell<i64>) -> Option<(i64, i64)> {
    Some((cell.lower(DIAL)?, cell.upper(DIAL)?))
}

/// The aggregate over documents: the componentwise sum of the score cells.
#[must_use]
pub fn aggregate(cells: &[Cell<i64>]) -> Cell<i64> {
    cells.iter().fold(Cell::zero(), |acc, cell| acc.add(*cell))
}

/// The shifts that keep a query's meet and its key inside `i64`.
///
/// One shift per term, so that the sum of the shifted weights' bit lengths stays inside
/// [`KEY_BITS`] / 2 — the key is the square of the meet's magnitude. The shifts are
/// common to every candidate of the query, so the order cannot change; only the
/// resolution can.
#[must_use]
pub fn query_shifts(weights: &[i64]) -> Vec<u32> {
    let k = weights.len();
    if k == 0 {
        return Vec::new();
    }
    let mut shifts = vec![0u32; k];
    let mut bits: Vec<u32> = weights.iter().map(|w| bit_len(*w)).collect();
    let budget = KEY_BITS / 2;
    let total: u32 = bits.iter().sum();
    if total <= budget {
        return shifts;
    }
    // Take the reduction from the largest weights first, until the budget is met.
    let mut excess = total - budget;
    while excess > 0 {
        let mut best = 0usize;
        for i in 1..k {
            if bits[i] > bits[best] {
                best = i;
            }
        }
        if bits[best] == 0 {
            break;
        }
        bits[best] -= 1;
        shifts[best] += 1;
        excess -= 1;
    }
    shifts
}

/// The bit length of a non-negative weight.
fn bit_len(value: i64) -> u32 {
    (64 - value.unsigned_abs().leading_zeros()).max(1)
}

/// Shift a cell down by `shift` bits, keeping the slots non-negative.
#[must_use]
pub fn shift_cell(cell: Cell<i64>, shift: u32) -> Cell<i64> {
    if shift == 0 {
        return cell;
    }
    Cell::of(cell.a >> shift, cell.b >> shift)
}
