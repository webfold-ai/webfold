//! Passage ranking and cited answers over pages already converted to Markdown.
//!
//! Pure functions: no network, no model. A caller fetches pages, converts them, and hands the
//! text here. Ranking is BM25 over short passages, weighted by how many independent index
//! families returned the source, then re-selected with maximal marginal relevance so ten
//! near-copies of one sentence do not fill the answer. The quick answer is quoted verbatim from
//! a source, so it cannot be invented, but it can be the wrong sentence. When a model writes the
//! answer, `check_citations` tests each `[n]` against the passage it points at.

use std::collections::{BTreeMap, BTreeSet};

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
    for para in markdown.split("\n\n") {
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

/// BM25 (k1 1.2, b 0.75) of each passage against the query terms, with a small bonus when the
/// query's words appear together in order.
fn bm25(passages: &[String], terms: &[String], phrase: &str) -> Vec<f64> {
    let docs: Vec<Vec<String>> = passages.iter().map(|p| words(p)).collect();
    let n = docs.len() as f64;
    let avg = docs.iter().map(Vec::len).sum::<usize>() as f64 / n.max(1.0);
    let mut df: BTreeMap<&str, f64> = BTreeMap::new();
    for t in terms {
        df.insert(t, docs.iter().filter(|d| d.contains(t)).count() as f64);
    }
    docs.iter()
        .zip(passages)
        .map(|(d, p)| {
            let len = d.len() as f64;
            let mut s = 0.0;
            for t in terms {
                let tf = d.iter().filter(|w| *w == t).count() as f64;
                if tf == 0.0 {
                    continue;
                }
                let idf = (1.0 + (n - df[t.as_str()] + 0.5) / (df[t.as_str()] + 0.5)).ln();
                s += idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * len / avg.max(1.0)));
            }
            if !phrase.is_empty() && p.to_lowercase().contains(phrase) {
                s *= 1.25;
            }
            s
        })
        .collect()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let i = a.intersection(b).count() as f64;
    let u = a.union(b).count() as f64;
    if u == 0.0 {
        0.0
    } else {
        i / u
    }
}

/// Rank passages of all `sources` for `query` and pick `k` with MMR (lambda 0.7).
pub fn rank(query: &str, sources: &[Source], k: usize, max_words: usize) -> Vec<Passage> {
    let terms = query_terms(query);
    let phrase = words(query).join(" ");
    let mut texts = Vec::new();
    let mut owner = Vec::new();
    for (i, s) in sources.iter().enumerate() {
        for p in split_passages(&s.markdown, max_words) {
            texts.push(p);
            owner.push(i);
        }
    }
    if texts.is_empty() || terms.is_empty() {
        return Vec::new();
    }
    let base = bm25(&texts, &terms, &phrase);
    let top = base.iter().cloned().fold(0.0f64, f64::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let scored: Vec<f64> = base
        .iter()
        .zip(&owner)
        .map(|(b, &o)| b / top * (1.0 + 0.15 * (sources[o].agree.max(1) - 1) as f64))
        .collect();
    let sets: Vec<BTreeSet<String>> = texts
        .iter()
        .map(|t| words(t).into_iter().collect())
        .collect();
    let mut chosen: Vec<usize> = Vec::new();
    let mut left: Vec<usize> = (0..texts.len()).filter(|&i| scored[i] > 0.0).collect();
    while chosen.len() < k && !left.is_empty() {
        // A passage that repeats one already chosen adds nothing, however well it scores.
        left.retain(|&i| chosen.iter().all(|&c| jaccard(&sets[i], &sets[c]) < 0.8));
        if left.is_empty() {
            break;
        }
        let (pos, _) = left
            .iter()
            .enumerate()
            .map(|(pos, &i)| {
                let redundancy = chosen
                    .iter()
                    .map(|&c| jaccard(&sets[i], &sets[c]))
                    .fold(0.0, f64::max);
                (pos, 0.7 * scored[i] - 0.3 * redundancy)
            })
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .expect("left is non-empty");
        chosen.push(left.remove(pos));
    }
    chosen
        .into_iter()
        .map(|i| Passage {
            source: owner[i],
            text: texts[i].clone(),
            score: scored[i],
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
        p.push_str(&format!(
            "[{}] ({}) {}\n\n",
            i + 1,
            sources[ps.source].url,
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
}
