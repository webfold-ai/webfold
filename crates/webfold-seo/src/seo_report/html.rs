//! Small HTML readers for the page table: tags with attributes, visible text, paragraphs,
//! keywords and a readability score.
//!
//! `crate::seo_rules` keeps its own text helpers in private modules, so the table reads the HTML
//! directly here. Entity decoding uses `crate::dom::decode_html_entities`.

use std::collections::BTreeMap;

/// Elements whose content is never visible text.
/// Inline elements: their tags separate no words, so `<i>two</i>.` reads as `two.`.
const INLINE: [&str; 30] = [
    "a", "abbr", "b", "bdi", "bdo", "cite", "data", "dfn", "em", "font", "i", "kbd", "mark", "q",
    "s", "samp", "small", "span", "strong", "sub", "sup", "time", "tt", "u", "var", "wbr", "del",
    "ins", "label", "big",
];
const RAW_TEXT: [&str; 6] = ["script", "style", "noscript", "code", "pre", "template"];

/// Every start tag named `name`, as its attributes (names lowercased, values entity-decoded).
/// Comments are ignored. Bounded by the input length.
pub fn tags(html: &str, name: &str) -> Vec<Vec<(String, String)>> {
    let html = strip_comments(html);
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&needle) {
        let at = from + rel;
        let after = at + needle.len();
        from = after;
        let next = lower.as_bytes().get(after).copied();
        if !matches!(next, Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')) {
            continue;
        }
        let (attrs, end) = attributes(&html, after);
        out.push(attrs);
        from = end.max(from);
    }
    out
}

/// Attribute value by name, or `None`.
pub fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// Parse the attributes of one start tag beginning at `pos` (just after the tag name). Returns
/// the attributes and the index just past the closing `>`.
fn attributes(html: &str, pos: usize) -> (Vec<(String, String)>, usize) {
    let b = html.as_bytes();
    let mut i = pos;
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() {
            return (attrs, b.len());
        }
        if b[i] == b'>' {
            return (attrs, i + 1);
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let key = html[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let quote = b[i];
                i += 1;
                let vstart = i;
                while i < b.len() && b[i] != quote {
                    i += 1;
                }
                value = crate::dom::decode_html_entities(&html[vstart..i.min(b.len())]);
                i = (i + 1).min(b.len());
            } else {
                let vstart = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = crate::dom::decode_html_entities(&html[vstart..i]);
            }
        }
        if !key.is_empty() {
            attrs.push((key, value));
        } else if i == start {
            // A stray character that is neither a name nor a value: step over it.
            i += 1;
        }
    }
}

/// Remove `<!-- ... -->` comments.
pub fn strip_comments(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The visible text of a document: raw-text elements and tags removed, entities decoded,
/// whitespace collapsed to single spaces.
pub fn visible_text(html: &str) -> String {
    let html = strip_comments(html);
    let lower = html.to_ascii_lowercase();
    let mut raw = String::with_capacity(html.len());
    let mut i = 0;
    while i < html.len() {
        let rest = &html[i..];
        let Some(c) = rest.chars().next() else { break };
        if c != '<' {
            raw.push(c);
            i += c.len_utf8();
            continue;
        }
        let skip = RAW_TEXT.iter().find(|name| {
            let tail = &lower[i + 1..];
            tail.starts_with(*name)
                && matches!(
                    tail.as_bytes().get(name.len()),
                    Some(b' ' | b'>' | b'\t' | b'\n' | b'\r' | b'/')
                )
        });
        if let Some(name) = skip {
            let close = format!("</{name}");
            let body_end = lower[i..].find(&close).map_or(html.len(), |k| i + k);
            i = lower[body_end..]
                .find('>')
                .map_or(html.len(), |k| body_end + k + 1);
            raw.push(' ');
            continue;
        }
        let name: String = lower[i + 1..]
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        i = html[i..].find('>').map_or(html.len(), |k| i + k + 1);
        if !INLINE.contains(&name.as_str()) {
            raw.push(' ');
        }
    }
    collapse(&crate::dom::decode_html_entities(&raw))
}

/// Collapse runs of whitespace to one space and trim the ends.
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of each `<p>` element, visible text only.
pub fn paragraphs(html: &str) -> Vec<String> {
    elements(html, "p")
}

/// The visible text of each element named `name` (for example `h1`), in document order.
pub fn elements(html: &str, name: &str) -> Vec<String> {
    let html = strip_comments(html);
    let lower = html.to_ascii_lowercase();
    let open = format!("<{name}");
    let close = format!("</{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&open) {
        let at = from + rel;
        from = at + open.len();
        let next = lower.as_bytes().get(at + open.len()).copied();
        if !matches!(next, Some(b' ' | b'>' | b'\t' | b'\n' | b'\r' | b'/')) {
            continue;
        }
        let open_end = match lower[at..].find('>') {
            Some(k) => at + k + 1,
            None => break,
        };
        let end = lower[open_end..]
            .find(&close)
            .map_or(html.len(), |k| open_end + k);
        out.push(visible_text(&html[open_end..end]));
        from = end.max(from);
    }
    out
}

/// Flesch reading ease of `text`, or `None` when it has no words. The formula is the standard
/// one; syllables are counted as vowel groups with a silent trailing `e` removed.
pub fn flesch(text: &str) -> Option<f64> {
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphabetic))
        .collect();
    if words.is_empty() {
        return None;
    }
    let sentences = text
        .split(['.', '!', '?'])
        .filter(|s| s.chars().any(char::is_alphabetic))
        .count()
        .max(1);
    let syllables: usize = words.iter().map(|w| syllables(w)).sum();
    let wf = words.len() as f64;
    Some(206.835 - 1.015 * (wf / sentences as f64) - 84.6 * (syllables as f64 / wf))
}

/// The band name of a Flesch score.
pub fn flesch_class(score: f64) -> &'static str {
    match score {
        s if s >= 90.0 => "Very Easy",
        s if s >= 80.0 => "Easy",
        s if s >= 70.0 => "Fairly Easy",
        s if s >= 60.0 => "Standard",
        s if s >= 50.0 => "Fairly Difficult",
        s if s >= 30.0 => "Difficult",
        _ => "Very Difficult",
    }
}

fn syllables(word: &str) -> usize {
    let w: Vec<char> = word
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect();
    let mut count = 0;
    let mut prev_vowel = false;
    for &c in &w {
        let vowel = matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
        if vowel && !prev_vowel {
            count += 1;
        }
        prev_vowel = vowel;
    }
    if w.len() > 2 && w.last() == Some(&'e') && count > 1 && !prev_vowel_before_e(&w) {
        count -= 1;
    }
    count.max(1)
}

fn prev_vowel_before_e(w: &[char]) -> bool {
    w.len() >= 2 && matches!(w[w.len() - 2], 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// The most frequent content words of `text`, at most `n`, as `(word, count)`. Words are at
/// least three characters, contain a letter, are not stop words, and are ordered by count then
/// alphabetically.
pub fn keywords(text: &str, n: usize) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for raw in text.split(|c: char| !c.is_alphanumeric() && c != '\'') {
        let word = raw.trim_matches('\'').to_lowercase();
        if word.len() < 3
            || !word.chars().any(char::is_alphabetic)
            || word.chars().all(|c| c.is_ascii_digit())
            || STOP_WORDS.contains(&word.as_str())
        {
            continue;
        }
        *counts.entry(word).or_insert(0) += 1;
    }
    let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(n);
    ranked
}

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "are", "but", "not", "you", "all", "any", "can", "had", "her", "was",
    "one", "our", "out", "has", "have", "from", "they", "this", "that", "with", "will", "your",
    "what", "when", "where", "which", "who", "why", "how", "its", "it's", "about", "into", "than",
    "then", "them", "there", "these", "those", "their", "been", "being", "were", "would", "could",
    "should", "also", "just", "more", "most", "some", "such", "only", "over", "very", "each",
    "other", "here", "does", "did", "doing", "done", "get", "got", "make", "made", "may", "might",
    "must", "shall", "see", "use", "used", "using", "via", "per", "like", "much", "many", "own",
    "same", "too", "off", "his", "she", "him", "him", "http", "https", "www", "com", "org", "net",
    "per", "yes", "now", "new", "way", "any", "let", "lets", "etc",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_read_attributes_and_skip_comments() {
        let html =
            r#"<!-- <img src="no"> --><IMG SRC='a.png' alt="A &amp; B"><img src=b.jpg alt=>"#;
        let imgs = tags(html, "img");
        assert_eq!(imgs.len(), 2);
        assert_eq!(attr(&imgs[0], "src"), Some("a.png"));
        assert_eq!(attr(&imgs[0], "alt"), Some("A & B"));
        assert_eq!(attr(&imgs[1], "src"), Some("b.jpg"));
        assert_eq!(attr(&imgs[1], "alt"), Some(""));
    }

    #[test]
    fn visible_text_drops_scripts_tags_and_comments() {
        let html = "<html><head><title>T</title><script>var x = 1;</script></head>\
                    <body><!-- hidden --><p>Hello &amp; <b>world</b></p><style>p{}</style></body></html>";
        assert_eq!(visible_text(html), "T Hello & world");
    }

    #[test]
    fn paragraphs_are_visible_text_of_p_elements() {
        let html = "<p class=a>One <i>two</i>.</p><div>not</div><p>Three.</p>";
        assert_eq!(paragraphs(html), vec!["One two.", "Three."]);
    }

    #[test]
    fn flesch_is_high_for_short_plain_words() {
        let easy = flesch("The cat sat. The dog ran. We ate it.").unwrap_or(0.0);
        let hard = flesch(
            "Notwithstanding unprecedented interdisciplinary considerations, \
             institutionalization necessitates comprehensive reorganization.",
        )
        .unwrap_or(100.0);
        assert!(easy > 80.0, "{easy}");
        assert!(hard < 30.0, "{hard}");
        assert_eq!(flesch("123 456"), None);
        assert_eq!(flesch_class(85.0), "Easy");
    }

    #[test]
    fn keywords_skip_stop_words_and_rank_by_count() {
        let kw = keywords("Rust tools. Rust tools and the parser. Parser!", 2);
        assert_eq!(kw, vec![("parser".to_string(), 2), ("rust".to_string(), 2)]);
    }
}
