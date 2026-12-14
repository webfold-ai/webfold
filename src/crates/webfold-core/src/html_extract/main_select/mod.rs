//! Single-page main-content selection.
//!
//! Template-fold needs several pages of one site. One page has no recurrence to fold, so this
//! module decides block by block from what the page itself shows: the block's text shape, its
//! place among its neighbours, and the DOM it sat in (`BlockCtx`). `features` is the single
//! source of the model's input, used both to dump training data and to score at runtime.

pub mod ctx;
#[rustfmt::skip]
mod model;

use super::Block;
use ctx::BlockCtx;

/// Number of class/id sub-token bins per scope (`near`, `far`).
pub const BINS: usize = 64;
/// Numeric (non-bin) features.
pub const NUMERIC: usize = 40;
/// Lexical bins: which hashed lower-cased words (first `LEX_WORDS` of the block) the block holds.
pub const LEX_BINS: usize = 128;
const LEX_WORDS: usize = 24;
/// Total feature count: numeric, then `near` bins, then `far` bins, then lexical bins.
pub const NF: usize = NUMERIC + 2 * BINS + LEX_BINS;

/// FNV-1a bin of the first `LEX_WORDS` word tokens (link URLs excluded), as a 128-bit mask.
fn lexical_bins(md: &str) -> u128 {
    let mut mask = 0u128;
    let mut h = 0xcbf29ce484222325u64;
    let mut words = 0usize;
    let mut in_word = false;
    let mut in_url = false;
    let mut prev = ' ';
    for c in md.chars() {
        if in_url {
            if c == ')' {
                in_url = false;
            }
            prev = c;
            continue;
        }
        if c == '(' && prev == ']' {
            in_url = true;
            prev = c;
            continue;
        }
        if is_word(c) {
            for b in c.to_lowercase().to_string().bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
            in_word = true;
        } else if in_word {
            mask |= 1u128 << (h % LEX_BINS as u64);
            h = 0xcbf29ce484222325u64;
            in_word = false;
            words += 1;
            if words >= LEX_WORDS {
                return mask;
            }
        }
        prev = c;
    }
    if in_word {
        mask |= 1u128 << (h % LEX_BINS as u64);
    }
    mask
}

#[inline]
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `(word tokens, tokens inside link labels)` of a Markdown block.
fn word_counts(md: &str) -> (usize, usize) {
    let mut total = 0usize;
    let mut linked = 0usize;
    let mut in_word = false;
    let mut depth_label = false;
    let bytes: Vec<char> = md.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == '(' && i > 0 && bytes[i - 1] == ']' {
            // skip the URL part of `[label](url)`
            let mut j = i + 1;
            let mut depth = 1;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            i = j;
            in_word = false;
            depth_label = false;
            continue;
        }
        if c == '[' {
            depth_label = true;
        }
        if is_word(c) {
            if !in_word {
                total += 1;
                if depth_label {
                    linked += 1;
                }
                in_word = true;
            }
        } else {
            in_word = false;
        }
        i += 1;
    }
    (total, linked)
}

struct Shape {
    n: f32,
    chars: f32,
    link_share: f32,
    links: f32,
    heading: f32,
    list: f32,
    table: f32,
    sentence_end: f32,
    digit_ratio: f32,
    upper_ratio: f32,
    currency: f32,
    key: u64,
}

fn shape(md: &str) -> Shape {
    let (n, linked) = word_counts(md);
    let body = md.trim();
    let chars = body.chars().count().max(1) as f32;
    let letters: Vec<char> = body.chars().collect();
    let digits = letters.iter().filter(|c| c.is_ascii_digit()).count() as f32;
    let upper = letters.iter().filter(|c| c.is_uppercase()).count() as f32;
    let first = body.chars().next();
    let last = body.chars().last();
    let mut key = 0xcbf29ce484222325u64;
    for b in body.to_lowercase().bytes() {
        key ^= b as u64;
        key = key.wrapping_mul(0x100000001b3);
    }
    Shape {
        n: n as f32,
        chars,
        link_share: if n == 0 {
            0.0
        } else {
            linked as f32 / n as f32
        },
        links: body.matches("](").count() as f32,
        heading: (first == Some('#')) as u8 as f32,
        list: matches!(first, Some('-' | '*' | '+') | Some('0'..='9')) as u8 as f32,
        table: body.contains('|') as u8 as f32,
        sentence_end: matches!(last, Some('.' | '!' | '?' | '"' | '”' | ')')) as u8 as f32,
        digit_ratio: digits / chars,
        upper_ratio: upper / chars,
        currency: body.contains(['$', '€', '£']) as u8 as f32,
        key,
    }
}

/// One feature row per block. `blocks.len() == ctxs.len()` is required.
pub fn features(blocks: &[Block], ctxs: &[BlockCtx]) -> Vec<[f32; NF]> {
    debug_assert_eq!(blocks.len(), ctxs.len());
    let shapes: Vec<Shape> = blocks.iter().map(|b| shape(&b.md)).collect();
    let n_blocks = blocks.len();
    let long: Vec<usize> = shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.n >= 40.0 && s.link_share < 0.3)
        .map(|(i, _)| i)
        .collect();
    let mut sorted_n: Vec<f32> = shapes.iter().map(|s| s.n).collect();
    sorted_n.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted_n.get(sorted_n.len() / 2).copied().unwrap_or(0.0);
    let total_words: f32 = shapes.iter().map(|s| s.n).sum();
    let mut dup = std::collections::HashMap::<u64, u32>::new();
    for s in &shapes {
        *dup.entry(s.key).or_insert(0) += 1;
    }
    let mut rows = Vec::with_capacity(n_blocks);
    for (i, s) in shapes.iter().enumerate() {
        let c = &ctxs[i];
        let dist_long = long
            .iter()
            .map(|&j| (i as i64 - j as i64).unsigned_abs())
            .min()
            .unwrap_or(99) as f32;
        let (first_long, last_long) = (long.first().copied(), long.last().copied());
        let in_span = match (first_long, last_long) {
            (Some(a), Some(b)) => (a <= i && i <= b) as u8 as f32,
            _ => 0.0,
        };
        let prev = if i > 0 { Some(&shapes[i - 1]) } else { None };
        let next = shapes.get(i + 1);
        let numeric: [f32; NUMERIC] = [
            s.n,
            s.chars,
            s.link_share,
            s.links,
            s.heading,
            s.list,
            s.table,
            s.sentence_end,
            s.digit_ratio,
            s.upper_ratio,
            s.currency,
            i as f32 / n_blocks.max(1) as f32,
            i as f32,
            (n_blocks - i) as f32,
            n_blocks as f32,
            long.len() as f32,
            median,
            *dup.get(&s.key).unwrap_or(&1) as f32,
            dist_long,
            in_span,
            first_long.map_or(-99.0, |a| i as f32 - a as f32),
            last_long.map_or(-99.0, |b| i as f32 - b as f32),
            prev.map_or(-1.0, |p| p.n),
            next.map_or(-1.0, |p| p.n),
            prev.map_or(-1.0, |p| p.link_share),
            next.map_or(-1.0, |p| p.link_share),
            total_words,
            (c.flags & 1) as f32,
            ((c.flags >> 1) & 1) as f32,
            ((c.flags >> 2) & 1) as f32,
            ((c.flags >> 3) & 1) as f32,
            ((c.flags >> 4) & 1) as f32,
            ((c.flags >> 5) & 1) as f32,
            ((c.flags >> 6) & 1) as f32,
            ((c.flags >> 7) & 1) as f32,
            ((c.flags >> 8) & 1) as f32,
            ((c.flags >> 9) & 1) as f32,
            ((c.flags >> 10) & 1) as f32 + ((c.flags >> 11) & 1) as f32,
            c.depth as f32,
            if i > 0 && i + 1 < n_blocks { 1.0 } else { 0.0 },
        ];
        let mut row = [0f32; NF];
        row[..NUMERIC].copy_from_slice(&numeric);
        for b in 0..BINS {
            row[NUMERIC + b] = ((c.near >> b) & 1) as f32;
            row[NUMERIC + BINS + b] = ((c.far >> b) & 1) as f32;
        }
        let lex = lexical_bins(&blocks[i].md);
        for b in 0..LEX_BINS {
            row[NUMERIC + 2 * BINS + b] = ((lex >> b) & 1) as f32;
        }
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_counts_ignore_link_urls_and_count_label_words() {
        assert_eq!(word_counts("plain words here"), (3, 0));
        assert_eq!(word_counts("see [the docs](https://x.y/a_b) now"), (4, 2));
    }

    #[test]
    fn rows_are_one_per_block_and_finite() {
        let html = "<article><h1>T</h1><p>Some words in a paragraph.</p></article><div class=\"sidebar\"><a href=\"/x\">Link</a></div>";
        let (b, c) = crate::html_extract::to_blocks_with_ctx(html, "");
        let rows = features(&b, &c);
        assert_eq!(rows.len(), b.len());
        assert!(rows.iter().flatten().all(|v| v.is_finite()));
    }
}

/// Stage-2 feature count: stage-1 row, its probability, eight neighbour probabilities (offsets
/// 1, 2, 3 and 5 each side), and six whole-page and window summaries.
pub const NF2: usize = NF + 1 + 8 + 6;
const NEIGHBOUR_OFFSETS: [usize; 4] = [1, 2, 3, 5];
/// Deepest tree in the generated model (`max_depth` 5 at training); bounds every traversal.
const MAX_TREE_DEPTH: usize = 8;

macro_rules! predict_fn {
    ($name:ident, $base:ident, $roots:ident, $feat:ident, $thr:ident, $left:ident, $right:ident, $val:ident) => {
        fn $name(row: &[f32]) -> f64 {
            let mut raw = model::$base;
            for &root in model::$roots.iter() {
                let mut node = root as usize;
                for _ in 0..=MAX_TREE_DEPTH {
                    let f = model::$feat[node];
                    if f == model::LEAF {
                        break;
                    }
                    node = if f64::from(row[f as usize]) <= model::$thr[node] {
                        model::$left[node] as usize
                    } else {
                        model::$right[node] as usize
                    };
                }
                raw += model::$val[node];
            }
            1.0 / (1.0 + (-raw).exp())
        }
    };
}
predict_fn!(
    predict1,
    STAGE1_BASE,
    STAGE1_ROOTS,
    STAGE1_FEAT,
    STAGE1_THR,
    STAGE1_LEFT,
    STAGE1_RIGHT,
    STAGE1_VAL
);
predict_fn!(
    predict2,
    STAGE2_BASE,
    STAGE2_ROOTS,
    STAGE2_FEAT,
    STAGE2_THR,
    STAGE2_LEFT,
    STAGE2_RIGHT,
    STAGE2_VAL
);

/// Stage-2 input for one page: the stage-1 row, its probability, the neighbours' and the page's.
fn stack(rows: &[[f32; NF]], p: &[f64]) -> Vec<[f32; NF2]> {
    let n = p.len();
    let w: Vec<f64> = rows.iter().map(|r| f64::from(r[0]) + 1.0).collect();
    let mut cs = Vec::with_capacity(n);
    let mut cw = Vec::with_capacity(n);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for i in 0..n {
        a += p[i] * w[i];
        b += w[i];
        cs.push(a);
        cw.push(b);
    }
    let (tot, wsum) = (a, b);
    let pmax = p.iter().copied().fold(f64::MIN, f64::max);
    let frac_hi = p.iter().filter(|&&x| x > 0.5).count() as f64 / n as f64;
    let wmean = tot / wsum;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let mut r = [0f32; NF2];
        r[..NF].copy_from_slice(&rows[i]);
        r[NF] = p[i] as f32;
        let mut c = NF + 1;
        for k in NEIGHBOUR_OFFSETS {
            r[c] = (if n > k && i >= k { p[i - k] } else { -1.0 }) as f32;
            r[c + 1] = (if n > k && i + k < n { p[i + k] } else { -1.0 }) as f32;
            c += 2;
        }
        r[c] = (cs[i] / tot.max(1e-9)) as f32;
        r[c + 1] = (cw[i] / cw[n - 1]) as f32;
        r[c + 2] = wmean as f32;
        r[c + 3] = pmax as f32;
        r[c + 4] = frac_hi as f32;
        let (lo, hi) = (i.saturating_sub(3), (i + 4).min(n));
        r[c + 5] = (p[lo..hi].iter().sum::<f64>() / (hi - lo) as f64) as f32;
        out.push(r);
    }
    out
}

/// Probability that each block is main content, from the two-stage model. Empty page -> empty.
pub fn content_probabilities(blocks: &[Block], ctxs: &[BlockCtx]) -> Vec<f64> {
    if blocks.is_empty() {
        return Vec::new();
    }
    let rows = features(blocks, ctxs);
    let p1: Vec<f64> = rows.iter().map(|r| predict1(r)).collect();
    stack(&rows, &p1).iter().map(|r| predict2(r)).collect()
}

/// Default keep threshold: the F1-optimal point on the development cross-validation, which also
/// keeps recall near 0.89. `0.5` trades recall for precision (see `docs/WCXB-MAIN-SELECT.md`).
pub const DEFAULT_THRESHOLD: f64 = 0.35;

/// Blocks judged main content at `threshold`; a page with no block above it is returned whole,
/// because an empty answer is worse than a noisy one.
pub fn select_main(blocks: Vec<Block>, ctxs: &[BlockCtx], threshold: f64) -> Vec<Block> {
    let probs = content_probabilities(&blocks, ctxs);
    if !probs.iter().any(|&p| p >= threshold) {
        return blocks;
    }
    blocks
        .into_iter()
        .zip(probs)
        .filter(|(_, p)| *p >= threshold)
        .map(|(b, _)| b)
        .collect()
}
