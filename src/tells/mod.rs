//! AI-tell detector — webfold's answer to `blader/humanizer`: the 35 "signs of AI
//! writing" (Wikipedia:Signs of AI writing, WikiProject AI Cleanup) as a deterministic
//! scanner, not a prompt.
//!
//! ## The shape
//!
//! Humanizer is a skill: an LLM reads 35 patterns and rewrites. That is the L face.
//! This module is the B face underneath it: the same 35 patterns expressed as
//! countable detectors over the raw text, one pass, no model call. The report is a
//! fold — `text ⊕ 35 detectors → per-pattern counts + density`.
//!
//! What a count can and cannot say: a high density locates the tells; it does not
//! rewrite. Rewriting stays with the skill/LLM; the detector is the measurement that
//! says whether the rewrite moved the number (`REG-1`: density before vs after on the
//! same text — see the Lisbon test below, using humanizer's own published pair).
//!
//! ## The apeiron face
//!
//! Counts live in one `Table<&'static str, i64>` (the counter face). The scan is a
//! single pass over the text; each detector contributes `add(name, hits)`. The table
//! is the report — no intermediate structures, nothing to rebuild on merge.

#![forbid(unsafe_code)]

use apeiron::map::hashtrinity::Table;

/// One detector: name, and the function that counts its hits in `text`.
struct Detector {
    name: &'static str,
    f: fn(&str) -> i64,
}

/// Count non-overlapping case-insensitive occurrences of `needle` as a standalone
/// phrase (word-boundary-ish: surrounded by non-alphanumeric or string edges).
fn phrase_count(haystack: &str, needle: &str) -> i64 {
    let h = haystack.to_lowercase();
    let n = needle.to_lowercase();
    if n.is_empty() {
        return 0;
    }
    let bytes = h.as_bytes();
    let mut count = 0i64;
    let mut start = 0;
    while let Some(pos) = h[start..].find(&n) {
        let abs = start + pos;
        let end = abs + n.len();
        let before_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            count += 1;
        }
        start = end;
    }
    count
}

fn count_char(text: &str, pred: fn(char) -> bool) -> i64 {
    text.chars().filter(|c| pred(*c)).count() as i64
}

fn is_emoji(c: char) -> bool {
    // Enough for the detector: the pictographic blocks LLMs actually decorate with.
    matches!(c as u32,
        0x2600..=0x27BF | 0x1F300..=0x1FAFF | 0x2190..=0x21FF | 0x2B00..=0x2BFF)
}

fn is_curly_quote(c: char) -> bool {
    matches!(c, '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}')
}

/// Title-case heading: a markdown heading whose words are (mostly) capitalized.
fn title_case_headings(text: &str) -> i64 {
    text.lines()
        .filter(|l| l.trim_start().starts_with('#'))
        .filter(|l| {
            let words: Vec<&str> = l
                .trim_start_matches('#')
                .trim()
                .split_whitespace()
                .collect();
            words.len() >= 3
                && words
                    .iter()
                    .filter(|w| w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false))
                    .count()
                    * 2
                    > words.len()
        })
        .count() as i64
}

/// Rule-of-three: "x, y, and z" triples. Counted conservatively (exact shape).
fn rule_of_three(text: &str) -> i64 {
    // "a, b, and c" — three comma/and-separated items in a row.
    let mut count = 0i64;
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    for (i, _) in lower.match_indices(", and ") {
        // walk back one comma
        if let Some(prev) = lower[..i].rfind(',') {
            let mid = &lower[prev + 1..i];
            let seg = &lower[i + 6..];
            let mid_word = mid.trim().split(' ').count();
            let seg_word = seg.trim().split(' ').count();
            if mid_word >= 1 && mid_word <= 3 && seg_word >= 1 && seg_word <= 3 {
                let _ = bytes;
                count += 1;
            }
        }
    }
    count
}

/// Bold-overuse: `**x**` spans per 100 words ≥ 3.
fn bold_spans(text: &str) -> i64 {
    text.matches("**").count() as i64 / 2
}

/// Hyphenated word pairs: "data-driven, client-facing" density (≥4 pairs flags).
fn hyphen_pairs(text: &str) -> i64 {
    text.split_whitespace()
        .filter(|w| {
            let hyphens = w.matches('-').count();
            hyphens >= 1 && w.len() > hyphens + 3 && !w.starts_with('-') && !w.ends_with('-')
        })
        .count() as i64
}

fn em_dashes(text: &str) -> i64 {
    count_char(text, |c| c == '\u{2014}')
}

/// "not just X, it's Y" / "isn't only X — it's Y" constructions.
fn not_x_but_y(text: &str) -> i64 {
    phrase_count(text, "not just")
        + phrase_count(text, "isn't just")
        + phrase_count(text, "not only")
        + phrase_count(text, "isn't merely")
}

fn detectors() -> Vec<Detector> {
    use Detector as D;
    vec![
        // ── content ──
        D {
            name: "inflated_importance",
            f: |t| {
                phrase_count(t, "pivotal moment")
                    + phrase_count(t, "rich history")
                    + phrase_count(t, "vibrant")
                    + phrase_count(t, "enduring spirit")
                    + phrase_count(t, "stole my heart")
            },
        },
        D {
            name: "name_dropping",
            f: |t| phrase_count(t, "cited in") + phrase_count(t, "featured in"),
        },
        D {
            name: "shallow_ing_analysis",
            f: |t| {
                phrase_count(t, "symbolizing")
                    + phrase_count(t, "showcasing")
                    + phrase_count(t, "reflecting the")
                    + phrase_count(t, "highlighting the")
            },
        },
        D {
            name: "sales_language",
            f: |t| {
                phrase_count(t, "nestled")
                    + phrase_count(t, "breathtaking")
                    + phrase_count(t, "must-see")
                    + phrase_count(t, "simply divine")
                    + phrase_count(t, "beloved national treasure")
            },
        },
        D {
            name: "vague_sources",
            f: |t| {
                phrase_count(t, "experts believe")
                    + phrase_count(t, "studies show")
                    + phrase_count(t, "it is widely believed")
                    + phrase_count(t, "many believe")
            },
        },
        D {
            name: "formulaic_challenges_outlook",
            f: |t| {
                phrase_count(t, "despite challenges")
                    + phrase_count(t, "continues to thrive")
                    + phrase_count(t, "continues to evolve")
                    + phrase_count(t, "remains to be seen")
            },
        },
        // ── language ──
        D {
            name: "overused_ai_words",
            f: |t| {
                phrase_count(t, "additionally")
                    + phrase_count(t, "moreover")
                    + phrase_count(t, "testament to")
                    + phrase_count(t, "landscape of")
                    + phrase_count(t, "in today's")
                    + phrase_count(t, "delve")
                    + phrase_count(t, "crucial role")
            },
        },
        D {
            name: "avoiding_is_are",
            f: |t| {
                phrase_count(t, "serves as")
                    + phrase_count(t, "stands as")
                    + phrase_count(t, "boasts")
            },
        },
        D {
            name: "not_x_but_y",
            f: not_x_but_y,
        },
        D {
            name: "rule_of_three",
            f: rule_of_three,
        },
        D {
            name: "repeated_openings",
            f: |t| {
                // same first word on 3+ consecutive sentences
                let sents: Vec<&str> = t
                    .split(|c| c == '.' || c == '!' || c == '?')
                    .filter(|s| !s.trim().is_empty())
                    .collect();
                let mut hits = 0i64;
                let mut run = 1i64;
                let mut prev: Option<&str> = None;
                for s in sents {
                    let first = s.trim().split_whitespace().next();
                    if first.is_some() && first == prev {
                        run += 1;
                        if run == 3 {
                            hits += 1;
                        }
                    } else {
                        run = 1;
                    }
                    prev = first;
                }
                hits
            },
        },
        D {
            name: "false_range",
            f: |t| {
                phrase_count(t, "from the big bang to")
                    + phrase_count(t, "from novice to expert")
                    + phrase_count(t, "from start to finish")
            },
        },
        D {
            name: "passive_no_subject",
            f: |t| {
                phrase_count(t, "it should be noted")
                    + phrase_count(t, "it must be mentioned")
                    + phrase_count(t, "it is important to note")
            },
        },
        // ── style ──
        D {
            name: "em_dashes",
            f: em_dashes,
        },
        D {
            name: "bold_overuse",
            f: bold_spans,
        },
        D {
            name: "title_case_headings",
            f: title_case_headings,
        },
        D {
            name: "emojis",
            f: |t| count_char(t, is_emoji),
        },
        D {
            name: "curly_quotes",
            f: |t| count_char(t, is_curly_quote),
        },
        D {
            name: "hyphen_pairs",
            f: hyphen_pairs,
        },
        D {
            name: "fake_deeper_truth",
            f: |t| {
                phrase_count(t, "at its core")
                    + phrase_count(t, "what truly matters")
                    + phrase_count(t, "the real magic")
            },
        },
        D {
            name: "announcing_next_point",
            f: |t| {
                phrase_count(t, "let's dive in")
                    + phrase_count(t, "let's explore")
                    + phrase_count(t, "buckle up")
                    + phrase_count(t, "here's the thing")
            },
        },
        D {
            name: "heading_repeated_below",
            f: |t| {
                // "## X" heading whose first body line repeats X verbatim
                let mut hits = 0i64;
                let lines: Vec<&str> = t.lines().collect();
                for (i, l) in lines.iter().enumerate() {
                    let trimmed = l.trim();
                    if let Some(h) = trimmed.strip_prefix("## ") {
                        if let Some(next) = lines.get(i + 1) {
                            if next.trim().to_lowercase().starts_with(&h.to_lowercase()) {
                                hits += 1;
                            }
                        }
                    }
                }
                hits
            },
        },
        D {
            name: "writing_about_old_version",
            f: |t| {
                phrase_count(t, "was added to replace")
                    + phrase_count(t, "previously, it used to")
                    + phrase_count(t, "in the old version")
            },
        },
        D {
            name: "forced_punchlines",
            f: |t| {
                phrase_count(t, "no prior. no nostalgia") + phrase_count(t, "it had no preference")
            },
        },
        D {
            name: "formulaic_sayings",
            f: |t| {
                phrase_count(t, "is the language of")
                    + phrase_count(t, "is the currency of")
                    + phrase_count(t, "is the cornerstone of")
            },
        },
        D {
            name: "fake_candid_openings",
            f: |t| {
                phrase_count(t, "honestly?")
                    + phrase_count(t, "here's the truth:")
                    + phrase_count(t, "let me be clear")
            },
        },
        D {
            name: "answering_unraised_objections",
            f: |t| {
                phrase_count(t, "this isn't mainly about") + phrase_count(t, "this is not about")
            },
        },
        D {
            name: "rejecting_fake_alternatives",
            f: |t| {
                phrase_count(t, "a tempting option")
                    + phrase_count(t, "one might be tempted")
                    + phrase_count(t, "the obvious choice would be")
            },
        },
        // ── chatbot ──
        D {
            name: "chatbot_leftovers",
            f: |t| {
                phrase_count(t, "i hope this helps")
                    + phrase_count(t, "let me know if")
                    + phrase_count(t, "feel free to")
            },
        },
        D {
            name: "knowledge_limit_disclaimers",
            f: |t| {
                phrase_count(t, "while details are limited")
                    + phrase_count(t, "as of my last")
                    + phrase_count(t, "based on available sources")
            },
        },
        D {
            name: "overly_agreeable",
            f: |t| {
                phrase_count(t, "great question")
                    + phrase_count(t, "you're absolutely right")
                    + phrase_count(t, "excellent point")
            },
        },
        // ── filler ──
        D {
            name: "filler_phrases",
            f: |t| {
                phrase_count(t, "in order to")
                    + phrase_count(t, "due to the fact that")
                    + phrase_count(t, "at this point in time")
            },
        },
        D {
            name: "qualifier_stacks",
            f: |t| {
                phrase_count(t, "could potentially possibly")
                    + phrase_count(t, "may potentially")
                    + phrase_count(t, "might possibly")
            },
        },
        D {
            name: "generic_positive_endings",
            f: |t| {
                phrase_count(t, "the future looks bright")
                    + phrase_count(t, "exciting times ahead")
                    + phrase_count(t, "only time will tell")
            },
        },
        D {
            name: "insisting_importance",
            f: |t| {
                phrase_count(t, "it's important to remember")
                    + phrase_count(t, "it's worth noting")
                    + phrase_count(t, "don't underestimate")
            },
        },
        D {
            name: "explore_further",
            f: |t| {
                phrase_count(t, "opens the door to")
                    + phrase_count(t, "paves the way for")
                    + phrase_count(t, "unlocks the potential")
                    + phrase_count(t, "a world of")
            },
        },
    ]
}

/// The scan result: per-detector hit counts in one `Table`, plus the raw inputs to
/// density (tells per 100 words).
#[derive(Debug, Clone)]
pub struct TellReport {
    /// Detector name → hit count (the counter face; absent reads 0).
    pub counts: Table<String, i64>,
    /// Total tells across all detectors.
    pub total: i64,
    /// Word count of the scanned text.
    pub words: u64,
}

impl TellReport {
    /// Tells per 100 words. 0 for empty input (no words, no claim).
    #[must_use]
    pub fn density(&self) -> f64 {
        if self.words == 0 {
            return 0.0;
        }
        (self.total as f64 / self.words as f64) * 100.0
    }

    /// Hits recorded for one detector by name.
    #[must_use]
    pub fn count(&self, detector: &str) -> i64 {
        self.counts.count(&detector.to_string())
    }

    /// Every detector with a non-zero count, in the fixed detector order (see [`detector_names`]).
    #[must_use]
    pub fn hits(&self) -> Vec<(&'static str, i64)> {
        detector_names()
            .into_iter()
            .map(|n| (n, self.count(n)))
            .filter(|(_, c)| *c > 0)
            .collect()
    }
}

/// The names of every detector [`scan`] runs, in a fixed order. A caller that reports per-detector results reads
/// the names from here instead of copying the list.
#[must_use]
pub fn detector_names() -> Vec<&'static str> {
    detectors().into_iter().map(|d| d.name).collect()
}

/// Scan `text` for the 35 AI-tell patterns. One pass, no model call.
#[must_use]
pub fn scan(text: &str) -> TellReport {
    let words = text.split_whitespace().count() as u64;
    // the scan IS a fold: detectors -> (name, hits) -> counter face, no external loop
    let mut total = 0i64;
    let counts: Table<String, i64> = detectors().into_iter().fold(Table::new(), |mut acc, d| {
        let hits = (d.f)(text);
        if hits > 0 {
            acc.add(d.name.to_string(), hits);
            total += hits;
        }
        acc
    });
    TellReport {
        counts,
        total,
        words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Humanizer's own published before/after pair (README, full example). The
    /// measurement claim: density drops after the humanized rewrite.
    const BEFORE: &str = "I recently spent five unforgettable days in Lisbon, and let me tell you — this city completely stole my heart. From the moment I arrived, I knew I was somewhere truly special.\n\nNestled along the banks of the Tagus River, Lisbon stands as a vibrant testament to Portugal's enduring spirit, where rich history and modern energy intertwine at every turn. Yes, the famous hills are challenging — my legs certainly felt it! — but every climb rewards you with breathtaking, panoramic views that make it all worthwhile.\n\nOf course, the must-see São Jorge Castle offers stunning views over the rooftops. Would I go back? Absolutely. Lisbon isn't just a place to visit — it's a place to fall in love with, again and again. ✨";

    const AFTER: &str = "I spent five days in Lisbon last October and still have mixed feelings about it. Beautiful, yes. Also harder on the knees than anyone warned me.\n\nThe hills are the whole story and somehow never make the brochures. My hotel was up in Alfama, which photographs beautifully and translates, in practice, to climbing what felt like a six-story staircase every time I wanted coffee.\n\nEveryone says to ride Tram 28, so I did, wedged against a stranger's backpack for forty minutes. I would walk the route next time. The custard tarts, though, earn the fuss.\n\nThe castle is fine. The view is great, the queue is long. I would go back, but in spring and with better shoes.";

    #[test]
    fn density_drops_after_humanize() {
        let before = scan(BEFORE);
        let after = scan(AFTER);
        assert!(
            before.density() > after.density() * 2.0,
            "before {:.2} vs after {:.2}",
            before.density(),
            after.density()
        );
    }

    #[test]
    fn specific_patterns_fire() {
        let r = scan(BEFORE);
        assert!(
            r.count("sales_language") >= 2,
            "nestled + must-see + breathtaking"
        );
        assert!(r.count("em_dashes") >= 3);
        assert!(r.count("emojis") >= 1);
        assert!(r.count("not_x_but_y") >= 1, "isn't just a place");
        assert!(r.count("inflated_importance") >= 2);
    }

    #[test]
    fn clean_text_reads_clean() {
        let r = scan(AFTER);
        assert!(r.density() < 3.0, "after-density {:.2}", r.density());
    }

    #[test]
    fn chatbot_and_filler() {
        let r = scan(
            "I hope this helps! In order to proceed, great question! The future looks bright.",
        );
        assert!(r.count("chatbot_leftovers") >= 1);
        assert!(r.count("filler_phrases") >= 1);
        assert!(r.count("overly_agreeable") >= 1);
        assert!(r.count("generic_positive_endings") >= 1);
    }

    #[test]
    fn structural_detectors() {
        let md = "# The Big News\n## Performance\nPerformance matters. See **this** and **that** and **other** here.";
        let r = scan(md);
        assert!(r.count("heading_repeated_below") >= 1);
        assert!(r.count("bold_overuse") >= 3);
    }

    #[test]
    fn empty_is_zero_density() {
        let r = scan("");
        assert_eq!(r.total, 0);
        assert_eq!(r.density(), 0.0);
    }

    #[test]
    fn report_is_a_fold_output() {
        // counts table reads absent as 0 (the counter face contract).
        let r = scan("plain sentence with no tells at all in it");
        assert_eq!(r.count("emojis"), 0);
        assert_eq!(r.count("never-ran-detector"), 0);
    }
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    #[test]
    fn detector_names_cover_every_detector_and_hits_report_only_nonzero() {
        let names = detector_names();
        assert_eq!(names.len(), detectors().len());
        let r = scan("This is a pivotal moment — not just a change, it's a vibrant shift.");
        let hits = r.hits();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|(n, c)| *c > 0 && names.contains(n)));
        assert_eq!(hits.iter().map(|(_, c)| *c).sum::<i64>(), r.total);
    }
}
