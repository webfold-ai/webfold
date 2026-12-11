//! Text, date and URL helpers shared by the content rules.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

/// Most words hashed into one simhash fingerprint.
const SIMHASH_WORDS: usize = 20_000;

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

const STOPWORDS: &[&str] = &[
    "a",
    "about",
    "above",
    "after",
    "again",
    "against",
    "all",
    "also",
    "am",
    "an",
    "and",
    "any",
    "are",
    "around",
    "as",
    "at",
    "be",
    "because",
    "been",
    "before",
    "being",
    "below",
    "between",
    "both",
    "but",
    "by",
    "can",
    "could",
    "did",
    "do",
    "does",
    "doing",
    "down",
    "during",
    "each",
    "either",
    "else",
    "even",
    "ever",
    "every",
    "few",
    "for",
    "from",
    "further",
    "get",
    "gets",
    "had",
    "has",
    "have",
    "having",
    "he",
    "her",
    "here",
    "hers",
    "herself",
    "him",
    "himself",
    "his",
    "how",
    "however",
    "i",
    "if",
    "in",
    "into",
    "is",
    "it",
    "its",
    "itself",
    "just",
    "like",
    "may",
    "me",
    "might",
    "more",
    "most",
    "much",
    "must",
    "my",
    "myself",
    "no",
    "nor",
    "not",
    "now",
    "of",
    "off",
    "on",
    "once",
    "only",
    "or",
    "other",
    "ought",
    "our",
    "ours",
    "ourselves",
    "out",
    "over",
    "own",
    "per",
    "same",
    "she",
    "should",
    "so",
    "some",
    "such",
    "than",
    "that",
    "the",
    "their",
    "theirs",
    "them",
    "themselves",
    "then",
    "there",
    "these",
    "they",
    "this",
    "those",
    "through",
    "to",
    "too",
    "under",
    "until",
    "up",
    "upon",
    "us",
    "very",
    "was",
    "we",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "whom",
    "why",
    "will",
    "with",
    "would",
    "you",
    "your",
    "yours",
    "yourself",
    "yourselves",
    "our",
    "see",
    "use",
    "make",
    "made",
    "new",
    "one",
    "way",
    "well",
    "many",
    "take",
    "know",
    "come",
    "find",
    "give",
    "want",
    "need",
    "best",
    "top",
    "free",
    "time",
    "year",
    "day",
    "help",
    "good",
    "great",
];

/// Lowercased runs of alphanumeric characters.
pub fn words_lower(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub fn word_count(s: &str) -> usize {
    words_lower(s).len()
}

pub fn is_stopword(word: &str) -> bool {
    STOPWORDS.contains(&word)
}

/// Simhash of the distinct three-word runs in `text`. `None` with fewer than three words.
pub fn simhash(text: &str) -> Option<u64> {
    let words: Vec<String> = words_lower(text).into_iter().take(SIMHASH_WORDS).collect();
    if words.len() < 3 {
        return None;
    }
    let mut seen = HashSet::new();
    let mut weights = [0i64; 64];
    for run in words.windows(3) {
        let mut hasher = DefaultHasher::new();
        run.hash(&mut hasher);
        let value = hasher.finish();
        if seen.insert(value) {
            for (bit, weight) in weights.iter_mut().enumerate() {
                if (value >> bit) & 1 == 1 {
                    *weight += 1;
                } else {
                    *weight -= 1;
                }
            }
        }
    }
    let mut fingerprint = 0u64;
    for (bit, weight) in weights.iter().enumerate() {
        if *weight > 0 {
            fingerprint |= 1u64 << bit;
        }
    }
    Some(fingerprint)
}

pub fn hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Flesch reading ease of English prose. `None` below 100 words or 5 sentences.
pub fn flesch(text: &str) -> Option<f64> {
    let words = words_lower(text);
    let mut sentences = 0usize;
    let mut in_run = false;
    for c in text.chars() {
        let terminal = matches!(c, '.' | '!' | '?');
        if terminal && !in_run {
            sentences += 1;
        }
        in_run = terminal;
    }
    if words.len() < 100 || sentences < 5 {
        return None;
    }
    let total_syllables: usize = words.iter().map(|w| syllables(w)).sum();
    let asl = words.len() as f64 / sentences as f64;
    let asw = total_syllables as f64 / words.len() as f64;
    Some(206.835 - 1.015 * asl - 84.6 * asw)
}

/// Vowel-group syllable estimate with the usual silent-e adjustment.
fn syllables(word: &str) -> usize {
    let mut groups = 0usize;
    let mut previous_vowel = false;
    for c in word.chars() {
        let vowel = matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
        if vowel && !previous_vowel {
            groups += 1;
        }
        previous_vowel = vowel;
    }
    if word.ends_with('e') && !word.ends_with("le") && groups > 1 {
        groups -= 1;
    }
    groups.max(1)
}

/// The current UTC date as (year, month, day).
pub fn today() -> (i32, u32, u32) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    civil_from_days(secs.div_euclid(86_400))
}

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
#[cfg(test)]
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month, day)
}

/// Parse an ISO date (`2026-03-12`, optionally followed by a time) or an English date written
/// as `12 March 2026` or `March 12, 2026`. Returns (year, month, day).
pub fn parse_date(text: &str) -> Option<(i32, u32, u32)> {
    let t = text.trim();
    let bytes = t.as_bytes();
    if bytes.len() >= 10
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[7] == b'-'
    {
        let year: i32 = t.get(..4)?.parse().ok()?;
        let month: u32 = t.get(5..7)?.parse().ok()?;
        let day: u32 = t.get(8..10)?.parse().ok()?;
        return valid(year, month, day);
    }
    let parts: Vec<&str> = t
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|p| !p.is_empty())
        .collect();
    let year: i32 = parts
        .iter()
        .find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()))?
        .parse()
        .ok()?;
    let month = parts.iter().find_map(|p| month_number(p))?;
    let day: u32 = parts
        .iter()
        .find(|p| p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit()) && !p.is_empty())?
        .parse()
        .ok()?;
    valid(year, month, day)
}

fn valid(year: i32, month: u32, day: u32) -> Option<(i32, u32, u32)> {
    ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some((year, month, day))
}

/// The month number for an English month name or its three-letter abbreviation.
pub fn month_number(word: &str) -> Option<u32> {
    let w = word.to_ascii_lowercase();
    MONTHS
        .iter()
        .position(|name| w == *name || (w.len() == 3 && name.starts_with(&w)))
        .map(|i| i as u32 + 1)
}

/// Canonical form of an absolute URL for comparison: fragment dropped, trailing slash removed
/// from non-root paths, scheme and host lowercased. Unparseable input is returned trimmed.
pub fn norm_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let Ok(mut parsed) = url::Url::parse(trimmed) else {
        return trimmed.to_string();
    };
    parsed.set_fragment(None);
    let path = parsed.path().to_string();
    if path.len() > 1 && path.ends_with('/') {
        parsed.set_path(path.trim_end_matches('/'));
    }
    parsed.to_string()
}

/// `scheme://host[:port]` of an absolute URL, or `None`.
pub fn origin_of(raw: &str) -> Option<String> {
    url::Url::parse(raw.trim())
        .ok()
        .map(|u| u.origin().ascii_serialization())
}

/// Host of an absolute URL, lowercased, or empty.
pub fn host_lower(raw: &str) -> String {
    url::Url::parse(raw.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

/// Path of an absolute URL, lowercased; empty when unparseable.
pub fn path_lower(raw: &str) -> String {
    url::Url::parse(raw.trim())
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether `raw` is an absolute http or https URL.
pub fn is_http_url(raw: &str) -> bool {
    url::Url::parse(raw.trim())
        .map(|u| matches!(u.scheme(), "http" | "https"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwords_match_whole_words() {
        assert!(is_stopword("the"));
        assert!(!is_stopword("widget"));
    }

    #[test]
    fn civil_dates_round_trip() {
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (2026, 11, 22), (1969, 12, 31)] {
            let days = days_from_civil(i64::from(y), m, d);
            assert_eq!(civil_from_days(days), (y, m, d));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
    }

    #[test]
    fn parses_common_date_forms() {
        assert_eq!(parse_date("2026-03-12"), Some((2026, 3, 12)));
        assert_eq!(parse_date("2026-03-12T10:00:00Z"), Some((2026, 3, 12)));
        assert_eq!(parse_date("12 March 2026"), Some((2026, 3, 12)));
        assert_eq!(parse_date("March 3, 2025"), Some((2025, 3, 3)));
        assert_eq!(parse_date("25 Jun 2025 15:00:00 PST"), Some((2025, 6, 25)));
        assert_eq!(parse_date("sometime soon"), None);
        assert_eq!(parse_date("2026-13-01"), None);
    }

    #[test]
    fn simhash_is_stable_and_separates_unrelated_text() {
        let a = "the quick brown fox jumps over the lazy dog again and again today";
        let b = "the quick brown fox jumps over the lazy dog again and again today";
        assert_eq!(simhash(a), simhash(b));
        let c = "quarterly revenue figures show strong growth in the enterprise segment overall";
        let d = simhash(a).unwrap_or(0);
        let e = simhash(c).unwrap_or(0);
        assert!(hamming(d, e) > 5);
        assert_eq!(simhash("two words"), None);
    }

    #[test]
    fn flesch_needs_enough_text() {
        assert_eq!(flesch("Short text."), None);
        let para = "The cat sat on the mat. ".repeat(30);
        let score = flesch(&para).unwrap_or(0.0);
        assert!(score > 90.0, "simple prose should read easily, got {score}");
    }

    #[test]
    fn norm_url_drops_fragment_and_trailing_slash() {
        assert_eq!(
            norm_url("https://Example.com/a/#x"),
            "https://example.com/a"
        );
        assert_eq!(norm_url("https://example.com/"), "https://example.com/");
        assert_eq!(norm_url("not a url"), "not a url");
    }

    #[test]
    fn origin_and_host_helpers() {
        assert_eq!(
            origin_of("https://a.test:8443/x").as_deref(),
            Some("https://a.test:8443")
        );
        assert_eq!(host_lower("https://A.Test/x"), "a.test");
        assert!(is_http_url("http://a.test"));
        assert!(!is_http_url("mailto:a@b.test"));
    }
}
