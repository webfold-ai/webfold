//! Passage ranking and cited answers over pages already converted to Markdown.
//!
//! Pure functions: no network, no model. A caller fetches pages, converts them, and hands the
//! text here. Ranking is BM25 over short passages, weighted by how many independent index
//! families returned the source, then re-selected with maximal marginal relevance so ten
//! near-copies of one sentence do not fill the answer. The quick answer is quoted verbatim from
//! a source, so it cannot be invented, but it can be the wrong sentence. When a model writes the
//! answer, `check_citations` tests each `[n]` against the passage it points at.

use crate::doctree::tokenize;
use crate::postings::Postings;
use apeiron::map::hashtrinity::Table;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// One source page, already converted to Markdown.
#[derive(Debug, Clone)]
pub struct Source {
    pub url: String,
    pub title: String,
    pub markdown: String,
    /// Independent index families that returned this page (1 for a lone engine).
    pub agree: usize,
}

#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct Passage {
    /// Index into the caller's sources.
    pub source: usize,
    pub text: String,
    pub score: f64,
    /// Headings from the page's title down to the section this passage came from.
    pub heading_path: Vec<String>,
    /// Byte range of that section in the source's Markdown (`&markdown[a..b]` is the section).
    pub byte_range: (usize, usize),
}

const STOP: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "to", "in", "on", "for", "with", "is", "are", "was",
    "were", "be", "by", "as", "at", "it", "its", "this", "that", "from", "how", "what", "why",
    "when", "who", "do", "does", "did", "can", "i", "you", "we", "they", "he", "she", "not", "no",
    "if", "than", "then", "so", "but", "about",
];

/// Lower-cased alphanumeric words.
pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Query terms: words that are not stop words (all words when the query is only stop words).
pub fn query_terms(query: &str) -> Vec<String> {
    let all = words(query);
    let kept: Vec<String> = all
        .iter()
        .filter(|w| !STOP.contains(&w.as_str()))
        .cloned()
        .collect();
    if kept.is_empty() {
        all
    } else {
        kept
    }
}

fn link_share(line: &str) -> f64 {
    let total = words(line).len().max(1);
    let mut linked = 0usize;
    let mut rest = line;
    while let Some(a) = rest.find('[') {
        let Some(b) = rest[a..].find("](") else { break };
        linked += words(&rest[a + 1..a + b]).len();
        rest = &rest[a + b + 2..];
    }
    linked as f64 / total as f64
}

fn plain(line: &str) -> String {
    // Drop image markup, keep link labels (not their targets), drop numeric footnote links,
    // list/heading/quote markers and emphasis.
    let chars: Vec<char> = line
        .trim_start_matches(|c: char| matches!(c, '#' | '>' | '-' | '*' | '+') || c.is_whitespace())
        .chars()
        .collect();
    let mut s = String::with_capacity(chars.len());
    let mut i = 0;
    // end index (exclusive) of a balanced `(...)` starting at `open`, if any
    let paren_end = |open: usize| -> Option<usize> {
        let mut depth = 0usize;
        for (j, &c) in chars.iter().enumerate().skip(open) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ => {}
            }
        }
        None
    };
    while i < chars.len() {
        let c = chars[i];
        let image = c == '!' && chars.get(i + 1) == Some(&'[');
        if c == '[' || image {
            let open = if image { i + 1 } else { i };
            if let Some(close) = chars[open..]
                .iter()
                .position(|&x| x == ']')
                .map(|p| p + open)
            {
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(end) = paren_end(close + 1) {
                        let label: String = chars[open + 1..close].iter().collect();
                        let target: String = chars[close + 2..end - 1].iter().collect();
                        let footnote =
                            target.starts_with('#') && label.chars().all(|c| c.is_ascii_digit());
                        if !image && !footnote {
                            s.push_str(&label);
                        }
                        i = end;
                        continue;
                    }
                }
            }
        }
        if !matches!(c, '[' | ']' | '*' | '_' | '`') {
            s.push(c);
        }
        i += 1;
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Split Markdown into passages of at most `max_words` words. Short lines, link lists and lines
/// with almost no letters are dropped; a long paragraph is cut at sentence ends.
pub fn split_passages(markdown: &str, max_words: usize) -> Vec<String> {
    let mut out = Vec::new();
    // Page markers are bookkeeping, and a heading line is its own unit: neither belongs inside a
    // passage's text (the heading is carried as the passage's section path instead).
    let mut cleaned = String::with_capacity(markdown.len());
    for line in markdown.lines() {
        let t = line.trim();
        if t.starts_with("<!-- page ") && t.ends_with("-->") {
            cleaned.push_str("\n\n");
        } else if t.starts_with('#') {
            cleaned.push_str("\n\n");
            cleaned.push_str(line);
            cleaned.push_str("\n\n");
        } else {
            cleaned.push_str(line);
            cleaned.push('\n');
        }
    }
    for para in cleaned.split("\n\n") {
        let para = para.trim();
        if para.is_empty() || link_share(para) > 0.5 {
            continue;
        }
        let text = plain(&para.replace('\n', " "));
        let n = words(&text).len();
        if n < 6 || text.chars().filter(|c| c.is_alphabetic()).count() * 2 < text.chars().count() {
            continue;
        }
        if n <= max_words {
            out.push(text);
            continue;
        }
        let mut cur = String::new();
        let mut cur_n = 0usize;
        for sent in text.split_inclusive(['.', '!', '?']) {
            let sn = words(sent).len();
            if cur_n + sn > max_words && cur_n >= 6 {
                out.push(cur.trim().to_string());
                cur.clear();
                cur_n = 0;
            }
            cur.push_str(sent);
            cur_n += sn;
        }
        if cur_n >= 6 {
            out.push(cur.trim().to_string());
        }
    }
    out
}

/// Query-term frequencies per passage, as the postings face: `term -> [(passage, tf)]`, plus each
/// passage's length in tokens. Only the query's terms are indexed, so building it is one pass over
/// the passages' tokens and scoring touches only passages that hold a query term.
struct PassageIndex {
    postings: Postings,
    lengths: Vec<u32>,
}

impl PassageIndex {
    fn build(passages: &[String], terms: &[String]) -> Self {
        let mut wanted: Table<String, bool> = Table::with_capacity(terms.len() * 2);
        for t in terms {
            wanted.mark(t.clone());
        }
        let mut postings = Postings::new();
        let mut lengths = Vec::with_capacity(passages.len());
        for (doc, text) in passages.iter().enumerate() {
            let tokens = tokenize(text);
            lengths.push(tokens.len() as u32);
            let mut tf: Table<String, i64> = Table::with_capacity(8);
            for t in tokens {
                if wanted.has(&t) {
                    tf.add(t, 1);
                }
            }
            for (term, count) in tf.iter() {
                postings.insert(term, doc as u64, *count as u32);
            }
        }
        Self { postings, lengths }
    }

    /// BM25 of every passage against the query terms, term at a time over the postings, with a
    /// small bonus when the query's words appear together in order.
    fn scores(&self, passages: &[String], terms: &[String], phrase: &str) -> Vec<f64> {
        let n = passages.len() as u32;
        let avgdl = (self.lengths.iter().map(|&l| f64::from(l)).sum::<f64>() / f64::from(n.max(1)))
            .max(1.0) as f32;
        let params = iotadb_bm25::Params::default();
        let mut score = vec![0.0f64; passages.len()];
        let mut seen: Table<String, bool> = Table::with_capacity(terms.len() * 2);
        for t in terms {
            if seen.has(t) {
                continue; // a repeated query word counts once
            }
            seen.mark(t.clone());
            let list = self.postings.get(t);
            let df = list.len() as f32;
            for p in list {
                let d = p.doc_id as usize;
                score[d] += f64::from(iotadb_bm25::term(
                    p.term_freq as f32,
                    df,
                    n as f32,
                    self.lengths[d] as f32,
                    avgdl,
                    params,
                ));
            }
        }
        if !phrase.is_empty() {
            for (d, p) in passages.iter().enumerate() {
                if score[d] > 0.0 && p.to_lowercase().contains(phrase) {
                    score[d] *= 1.25;
                }
            }
        }
        score
    }
}

/// Jaccard of two sorted, de-duplicated id lists, by merge: O(a + b).
fn jaccard_ids(a: &[u32], b: &[u32]) -> f64 {
    let (mut i, mut j, mut inter) = (0usize, 0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => {
                inter += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    let union = a.len() + b.len() - inter;
    if union == 0 {
        0.0
    } else {
        inter as f64 / union as f64
    }
}

/// One section of a source the tree walk reached.
struct Section {
    source: usize,
    heading_path: Vec<String>,
    byte_range: (usize, usize),
    /// BM25 score of the section in the tree walk (0 when the whole page is used).
    score: f64,
    text: String,
}

/// Default size of a virtual page, in bytes. The tree's cost laws count pages, and a web page has
/// none, so the Markdown is cut into pages of about this size at paragraph boundaries; without
/// that every page is one page and the walk always returns the whole document.
pub const VIRTUAL_PAGE_BYTES: usize = 1500;

/// The Markdown cut into virtual pages of about `page_bytes` (never inside a code fence) and joined
/// with `<!-- page N -->` markers. Passage `byte_range`s index into this document.
pub fn paged_document(markdown: &str, page_bytes: usize) -> String {
    let mut pages: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_fence = false;
    for para in markdown.split("\n\n") {
        let fences = para.matches("```").count();
        if !cur.is_empty() && !in_fence && cur.len() + para.len() > page_bytes {
            pages.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push_str("\n\n");
        }
        cur.push_str(para);
        if fences % 2 == 1 {
            in_fence = !in_fence;
        }
    }
    if !cur.trim().is_empty() {
        pages.push(cur);
    }
    crate::doctree::DocTree::document_from_pages(&pages)
}

/// The sections of `source` that answer `query`: a PageIndex-shaped walk of the page's heading
/// tree (memoryfold's `doctree`: vectorless BM25 over titles, extractive summaries and bodies, beam
/// search, subtree merge by cost). A page without headings is read whole, so a flat page is not
/// lost; a headed page whose walk finds nothing that scores yields nothing.
fn sections_of(index: usize, source: &Source, query: &str, page_bytes: usize) -> Vec<Section> {
    use crate::doctree::{DocTree, WalkParams};
    let doc = paged_document(&source.markdown, page_bytes);
    let tree = DocTree::from_markdown(&doc);
    if tree.len() <= 2 {
        return vec![Section {
            source: index,
            heading_path: Vec::new(),
            byte_range: (0, doc.len()),
            score: 0.0,
            text: doc,
        }];
    }
    let hits = tree.search(
        query,
        WalkParams {
            beam: 4,
            max_hits: 6,
            routing: 1,
            trigger_pages: 1,
        },
    );
    hits.into_iter()
        .map(|h| {
            // `Hit.heading_path` is the ancestors only; the section's own title closes the path.
            let mut heading_path = h.heading_path;
            heading_path.push(h.title);
            Section {
                source: index,
                text: tree.section_text(h.node_id).to_string(),
                heading_path,
                byte_range: h.byte_range,
                score: h.score,
            }
        })
        .collect()
}

/// [`rank_with`] at the default virtual-page size.
pub fn rank(query: &str, sources: &[Source], k: usize, max_words: usize) -> Vec<Passage> {
    rank_with(query, sources, k, max_words, VIRTUAL_PAGE_BYTES)
}

/// Rank the passages of the sections the tree walk reached in all `sources` for `query` and pick
/// `k` with MMR (lambda 0.7). A passage scores by its BM25 against the query, weighted by how many
/// independent index families returned its source and by how well its section scored in the walk.
/// The per-source tree walks run in parallel on apeiron's worker pool (they share nothing, and
/// the pool's static partition is schedule-free, so the result does not depend on the schedule).
pub fn rank_with(
    query: &str,
    sources: &[Source],
    k: usize,
    max_words: usize,
    page_bytes: usize,
) -> Vec<Passage> {
    let terms: Vec<String> = query_terms(query)
        .iter()
        .flat_map(|t| tokenize(t))
        .collect();
    let phrase = words(query).join(" ");
    let slots: Vec<Mutex<Vec<Section>>> =
        (0..sources.len()).map(|_| Mutex::new(Vec::new())).collect();
    apeiron::map::hashtrinity::par::Pool::global().dispatch(sources.len(), |i| {
        let secs = sections_of(i, &sources[i], query, page_bytes);
        *slots[i]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = secs;
    });
    let sections: Vec<Section> = slots
        .into_iter()
        .flat_map(|m| {
            m.into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        })
        .collect();
    let best_section = sections.iter().map(|s| s.score).fold(0.0f64, f64::max);
    let mut texts = Vec::new();
    let mut owner = Vec::new(); // index into `sections`
    for (si, sec) in sections.iter().enumerate() {
        for p in split_passages(&sec.text, max_words) {
            texts.push(p);
            owner.push(si);
        }
    }
    if texts.is_empty() || terms.is_empty() {
        return Vec::new();
    }
    let base = PassageIndex::build(&texts, &terms).scores(&texts, &terms, &phrase);
    let top = base.iter().cloned().fold(0.0f64, f64::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let scored: Vec<f64> = base
        .iter()
        .zip(&owner)
        .map(|(b, &o)| {
            let sec = &sections[o];
            let section_weight = if best_section > 0.0 {
                0.5 + 0.5 * sec.score / best_section
            } else {
                1.0
            };
            b / top * (1.0 + 0.15 * (sources[sec.source].agree.max(1) - 1) as f64) * section_weight
        })
        .collect();
    // Term ids (one interner), then each passage as a sorted id set for merge-based Jaccard.
    let mut ids: Table<String, u32> = Table::with_capacity(texts.len() * 8);
    let sets: Vec<Vec<u32>> = texts
        .iter()
        .map(|t| {
            let mut v: Vec<u32> = tokenize(t)
                .into_iter()
                .map(|w| match ids.get(&w) {
                    Some(&id) => id,
                    None => {
                        let id = ids.len() as u32;
                        ids.put(w, id);
                        id
                    }
                })
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        })
        .collect();
    let mut chosen: Vec<usize> = Vec::new();
    let mut left: Vec<usize> = (0..texts.len()).filter(|&i| scored[i] > 0.0).collect();
    while chosen.len() < k && !left.is_empty() {
        // A passage that repeats one already chosen adds nothing, however well it scores.
        left.retain(|&i| {
            chosen
                .iter()
                .all(|&c| jaccard_ids(&sets[i], &sets[c]) < 0.8)
        });
        if left.is_empty() {
            break;
        }
        let (pos, _) = left
            .iter()
            .enumerate()
            .map(|(pos, &i)| {
                let redundancy = chosen
                    .iter()
                    .map(|&c| jaccard_ids(&sets[i], &sets[c]))
                    .fold(0.0, f64::max);
                (pos, 0.7 * scored[i] - 0.3 * redundancy)
            })
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .expect("left is non-empty");
        chosen.push(left.remove(pos));
    }
    chosen
        .into_iter()
        .map(|i| {
            let sec = &sections[owner[i]];
            Passage {
                source: sec.source,
                text: texts[i].clone(),
                score: scored[i],
                heading_path: sec.heading_path.clone(),
                byte_range: sec.byte_range,
            }
        })
        .collect()
}

/// Sentences that point elsewhere instead of saying anything.
const HATNOTE: &[&str] = &[
    "this article is about",
    "for other uses",
    "not to be confused",
    "redirects here",
    "may refer to",
    "see also",
    "for the",
    "this page is about",
    "disambiguation",
];

fn sentence_score(sentence: &str, terms: &[String]) -> f64 {
    let w = words(sentence);
    let covered = terms.iter().filter(|t| w.contains(t)).count() as f64;
    let lower = sentence.to_lowercase();
    let mut s = covered * 10.0;
    if [" is ", " are ", " was ", " were ", " has ", " have "]
        .iter()
        .any(|v| lower.contains(v))
    {
        s += 2.0;
    }
    if HATNOTE
        .iter()
        .any(|h| lower.starts_with(h) || lower.contains(h))
    {
        s -= 20.0;
    }
    s
}

/// The best-covering declarative sentence of the top passages, quoted verbatim, with its source.
/// Looks at the first three passages so a hatnote opening the best one does not decide the answer.
pub fn quick_answer(query: &str, passages: &[Passage]) -> Option<(String, usize)> {
    let terms = query_terms(query);
    passages
        .iter()
        .take(3)
        .flat_map(|p| {
            p.text
                .split_inclusive(['.', '!', '?'])
                .map(str::trim)
                .filter(|s| words(s).len() >= 4)
                .map(move |s| (s, p.source))
        })
        .max_by(|a, b| {
            sentence_score(a.0, &terms)
                .partial_cmp(&sentence_score(b.0, &terms))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(s, src)| (s.to_string(), src))
        .or_else(|| passages.first().map(|p| (p.text.clone(), p.source)))
}

/// Prompt asking a model to answer from numbered passages and cite them as `[n]`.
pub fn citation_prompt(query: &str, passages: &[Passage], sources: &[Source]) -> String {
    let mut p = String::from(
        "Answer the question using only the numbered passages. Cite every claim with the number of the \
         passage it comes from, like [1] or [2][3]. If the passages do not contain the answer, say so. \
         Do not use outside knowledge.\n\n",
    );
    for (i, ps) in passages.iter().enumerate() {
        let section = if ps.heading_path.is_empty() {
            String::new()
        } else {
            format!(" > {}", ps.heading_path.join(" > "))
        };
        p.push_str(&format!(
            "[{}] ({}{}) {}\n\n",
            i + 1,
            sources[ps.source].url,
            section,
            ps.text
        ));
    }
    p.push_str(&format!("Question: {query}\nAnswer:"));
    p
}

#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct CitationCheck {
    pub citation: usize,
    /// `[n]` points at a passage that was given to the model.
    pub exists: bool,
    /// Share of the sentence's content words found in that passage.
    pub support: f64,
    pub supported: bool,
}

/// Check each sentence's `[n]` markers against the passages. A citation is `supported` when the
/// passage exists and holds at least 40% of the sentence's content words. Lexical, so it catches a
/// wrong or invented reference but cannot prove a paraphrase is faithful.
pub fn check_citations(answer: &str, passages: &[Passage]) -> Vec<CitationCheck> {
    let mut out = Vec::new();
    for sentence in answer.split_inclusive(['.', '!', '?', '\n']) {
        let mut cites = Vec::new();
        let mut text = String::new();
        let mut it = sentence.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            if c == '[' {
                if let Some(end) = sentence[i..].find(']') {
                    if let Ok(n) = sentence[i + 1..i + end].trim().parse::<usize>() {
                        cites.push(n);
                        for _ in 0..end {
                            it.next();
                        }
                        continue;
                    }
                }
            }
            text.push(c);
        }
        let content: Vec<String> = words(&text)
            .into_iter()
            .filter(|w| !STOP.contains(&w.as_str()))
            .collect();
        for n in cites {
            let passage = n.checked_sub(1).and_then(|i| passages.get(i));
            let support = match (passage, content.is_empty()) {
                (Some(p), false) => {
                    let pw: BTreeSet<String> = words(&p.text).into_iter().collect();
                    content.iter().filter(|w| pw.contains(*w)).count() as f64 / content.len() as f64
                }
                _ => 0.0,
            };
            out.push(CitationCheck {
                citation: n,
                exists: passage.is_some(),
                support,
                supported: passage.is_some() && support >= 0.4,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(url: &str, md: &str, agree: usize) -> Source {
        Source {
            url: url.into(),
            title: url.into(),
            markdown: md.into(),
            agree,
        }
    }

    const OWN: &str = "# Ownership\n\nRust's ownership rules say each value has a single owner, and the value is dropped when the owner goes out of scope.\n\n[Home](/) [Docs](/docs) [Blog](/blog) [Contact](/c)\n\nBorrowing lets code use a value through a reference without taking ownership of it.";
    const NOISE: &str = "Subscribe to our newsletter for weekly cooking recipes and kitchen tips from our chefs today.\n\nThe weather in the city will be sunny with light winds across the weekend and cooler by monday.";

    #[test]
    fn link_lists_short_lines_and_noise_are_not_passages() {
        let p = split_passages(OWN, 90);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p.iter().all(|t| !t.contains("Contact")));
        assert!(split_passages("Home | About | Contact", 90).is_empty());
    }

    #[test]
    fn link_targets_images_and_footnote_markers_do_not_leak_into_passages() {
        let md = "The [smart pointer](https://en.wikipedia.org/wiki/Smart_pointer_(computing)) type tracks ownership of heap data![diagram](https://x.test/d.png) and frees it on drop.[3](#cite_note-3) Further reading follows here.";
        let p = split_passages(md, 90);
        assert_eq!(p.len(), 1);
        assert!(
            !p[0].contains("http") && !p[0].contains("cite_note") && !p[0].contains("diagram"),
            "{}",
            p[0]
        );
        assert!(
            p[0].contains("smart pointer type tracks ownership"),
            "{}",
            p[0]
        );
        assert!(!p[0].contains(".3 "), "footnote number removed: {}", p[0]);
    }

    #[test]
    fn long_paragraphs_are_cut_at_sentence_ends() {
        let para = (0..30)
            .map(|i| format!("Sentence number {i} has exactly seven words here."))
            .collect::<Vec<_>>()
            .join(" ");
        let p = split_passages(&para, 40);
        assert!(
            p.len() > 3 && p.iter().all(|t| words(t).len() <= 48 && t.ends_with('.')),
            "{p:?}"
        );
    }

    #[test]
    fn ranking_prefers_the_relevant_source_and_agreement_breaks_ties() {
        let sources = vec![
            src("https://noise.test/a", NOISE, 1),
            src("https://docs.test/own", OWN, 1),
        ];
        let r = rank("what is rust ownership", &sources, 3, 90);
        assert_eq!(r[0].source, 1);
        assert!(r[0].text.contains("single owner"));
        let twin = vec![
            src("https://a.test/", OWN, 1),
            src("https://b.test/", OWN, 3),
        ];
        assert_eq!(
            rank("rust ownership single owner", &twin, 1, 90)[0].source,
            1
        );
        assert!(rank("zzzz qqqq", &sources, 3, 90).is_empty());
    }

    #[test]
    fn mmr_does_not_fill_the_answer_with_copies() {
        let sources = vec![src("https://a.test/", OWN, 1), src("https://b.test/", OWN, 1), src("https://c.test/", "Ownership in Rust is about who is responsible for freeing memory, and the compiler checks it statically at build time.", 1)];
        let r = rank("rust ownership", &sources, 3, 90);
        let texts: BTreeSet<&str> = r.iter().map(|p| p.text.as_str()).collect();
        assert!(
            texts.len() >= 3,
            "the two copies of one sentence should not take two of three slots: {r:?}"
        );
    }

    #[test]
    fn quick_answer_is_verbatim_from_the_best_passage() {
        let sources = vec![src("https://docs.test/own", OWN, 1)];
        let r = rank("who owns a value in rust", &sources, 2, 90);
        let (s, from) = quick_answer("who owns a value in rust", &r).unwrap();
        assert_eq!(from, 0);
        assert!(OWN.contains(s.trim_end_matches('.')) || r[0].text.contains(&s));
        assert!(quick_answer("x", &[]).is_none());
    }

    #[test]
    fn quick_answer_skips_hatnotes_for_a_declarative_sentence() {
        let md = "This article is about the capital of Australia. For other uses, see Canberra (disambiguation).\n\nCanberra is the capital city of Australia and sits between Sydney and Melbourne in the south east.";
        let sources = vec![src("https://w.test/canberra", md, 1)];
        let r = rank("what is the capital of australia", &sources, 3, 90);
        let (s, _) = quick_answer("what is the capital of australia", &r).unwrap();
        assert!(s.starts_with("Canberra is the capital city"), "{s}");
    }

    #[test]
    fn citations_are_checked_against_the_passage_they_name() {
        let sources = vec![src("https://docs.test/own", OWN, 1)];
        let ps = rank("rust ownership", &sources, 2, 90);
        let good =
            "Each value has a single owner and is dropped when the owner goes out of scope [1].";
        let c = check_citations(good, &ps);
        assert_eq!(c.len(), 1);
        assert!(c[0].supported, "{c:?}");
        let invented = "Rust uses a tracing garbage collector to free memory [1].";
        assert!(!check_citations(invented, &ps)[0].supported);
        let missing = "Each value has a single owner [7].";
        let c = check_citations(missing, &ps);
        assert!(!c[0].exists && !c[0].supported);
        assert!(check_citations("No citations here.", &ps).is_empty());
    }

    #[test]
    fn prompt_numbers_passages_and_names_their_urls() {
        let sources = vec![src("https://docs.test/own", OWN, 1)];
        let ps = rank("rust ownership", &sources, 2, 90);
        let p = citation_prompt("rust ownership", &ps, &sources);
        assert!(p.contains("[1] (https://docs.test/own)") && p.ends_with("Answer:"));
    }

    const DOC: &str = "# Kubernetes guide\n\nA short introduction to the platform and how this guide is organised for new readers today.\n\n## Installation\n\nInstall the command line tool with your package manager and then verify the version it reports on your machine.\n\n## Pod lifecycle\n\nA pod moves through the phases Pending, Running, Succeeded and Failed, and the kubelet reports the current phase in the pod status field.\n\n### Init containers\n\nInit containers run to completion one after another before the app containers of the pod are started by the kubelet.\n\n## Networking\n\nEvery pod receives its own cluster IP address and containers in a pod share one network namespace for local communication.";

    #[test]
    fn the_section_walk_finds_the_right_section_and_keeps_provenance() {
        let sources = vec![src("https://k8s.test/guide", DOC, 1)];
        let r = rank_with("kubernetes pod lifecycle phases", &sources, 2, 90, 160);
        assert!(!r.is_empty());
        assert!(
            r[0].text.contains("Pending, Running, Succeeded and Failed"),
            "{:?}",
            r[0]
        );
        assert_eq!(
            r[0].heading_path.last().map(String::as_str),
            Some("Pod lifecycle"),
            "{:?}",
            r[0].heading_path
        );
        // the byte range is a real slice of the paged document and contains the passage
        let (a, b) = r[0].byte_range;
        let doc = paged_document(DOC, 160);
        assert!(doc[a..b].contains("Pending, Running, Succeeded and Failed"));
        // sections about other things are not read at all
        assert!(r.iter().all(|p| !p.text.contains("package manager")));
    }

    #[test]
    fn a_headed_page_with_no_matching_section_yields_nothing_but_a_flat_page_is_read_whole() {
        let sources = vec![src("https://k8s.test/guide", DOC, 1)];
        assert!(rank_with("quantum chromodynamics lattice", &sources, 3, 90, 160).is_empty());
        let flat = vec![src(
            "https://flat.test/",
            "Canberra is the capital city of Australia and the seat of its government today.",
            1,
        )];
        assert_eq!(rank("capital of australia", &flat, 3, 90).len(), 1);
    }

    #[test]
    fn the_prompt_names_the_section_a_passage_came_from() {
        let sources = vec![src("https://k8s.test/guide", DOC, 1)];
        let ps = rank_with("pod lifecycle phases", &sources, 2, 90, 160);
        let p = citation_prompt("pod lifecycle phases", &ps, &sources);
        assert!(
            p.contains("(https://k8s.test/guide > Kubernetes guide > Pod lifecycle) A pod moves"),
            "{p}"
        );
    }
}
