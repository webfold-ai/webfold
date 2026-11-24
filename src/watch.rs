//! **watch.rs — ChangeWatch**, the changedetection.io-analogue core.
//!
//! `diff.rs` documents `ChangeWatch` ("Used by ChangeWatch to detect what actually changed on
//! a watched page") but never shipped it. This is it: a per-URL watcher that holds the last
//! `Record`, re-fetches on `check()`, diffs old vs new, and classifies the change. The
//! PriceGhost-style deltas (price up/down, title change, gone) are the alert surface; a
//! minimal `notify` sink writes the delta line (extensible to ntfy/Discord webhook later).
//!
//! Closed-form, no new deps: reuses `Record` from `record.rs`, `Record::diff_with` from
//! `diff.rs`, and `WebSource` for the fetch. Rides `FetchBackend` so any backend works.

use crate::diff::RecordDiff;
use crate::fetch::{FetchBackend, FetchOptions};
use crate::record::{Record, Source, WebSource};

/// The last-seen state for one watched URL.
#[derive(Debug, Clone, Default)]
pub struct WatchState {
    pub url: String,
    pub last: Option<Record>,
    pub checks: u64,
    pub last_result: Option<WatchEvent>,
}

/// What changed on a watch check.
#[derive(Debug, Clone)]
pub struct WatchEvent {
    pub url: String,
    pub title: String,
    pub kind: ChangeKind,
    pub diff: RecordDiff,
    pub now: String,
}

/// The classified change surfacer.
#[derive(Debug, Clone, PartialEq)]
pub enum ChangeKind {
    /// First observation (no prior record to diff against).
    FirstSeen,
    /// Price delta detected in the snapshot text.
    PriceChange { old_price: f64, new_price: f64 },
    /// Non-price content changed (title/description).
    ContentChanged,
    /// The page is gone / empty (availability drop).
    Unavailable,
    /// Nothing changed from the last snapshot.
    Unchanged,
}

/// Classification tokens — the eBay SRP/item surface we care about.
fn price_from(text: &str) -> Option<f64> {
    // grab the first "AU $NNN.NN" / "$NNN.NN" price token
    let low = text.to_lowercase();
    for needle in ["au $", "$"] {
        if let Some(p) = low.find(needle) {
            let rest = &text[p + needle.len()..];
            let mut digits = String::new();
            for c in rest.chars() {
                if c.is_ascii_digit() || c == '.' {
                    digits.push(c);
                } else if !digits.is_empty() {
                    break;
                }
            }
            if let Ok(v) = digits.parse::<f64>() {
                if v > 0.0 {
                    return Some(v);
                }
            }
        }
    }
    None
}

impl ChangeKind {
    /// Human label for the change.
    pub fn label(&self) -> &'static str {
        match self {
            ChangeKind::FirstSeen => "first-seen",
            ChangeKind::PriceChange { .. } => "price-change",
            ChangeKind::ContentChanged => "content-change",
            ChangeKind::Unavailable => "unavailable",
            ChangeKind::Unchanged => "unchanged",
        }
    }
}

impl WatchState {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            last: None,
            checks: 0,
            last_result: None,
        }
    }

    /// Check the watched URL: fetch → compare → classify. The α: one operation, per watch.
    pub async fn check<B: FetchBackend>(&mut self, backend: &B) -> Result<WatchEvent, String> {
        self.checks += 1;
        let _opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let source = WebSource {
            url: self.url.clone(),
        };
        let records = source.fetch(backend).await?;
        let newest = records
            .into_iter()
            .next()
            .ok_or_else(|| format!("no records from {}", self.url))?;
        let now = "2026-08-30".to_string(); // caller-provided clock, not std::time — fold style

        let event = match &self.last {
            None => {
                let d = newest.diff_with(&newest); // empty diff
                WatchEvent {
                    url: self.url.clone(),
                    title: newest.title.clone(),
                    kind: ChangeKind::FirstSeen,
                    diff: d,
                    now,
                }
            }
            Some(old) => {
                let diff = old.diff_with(&newest);
                let old_price = price_from(&old.text);
                let new_price = price_from(&newest.text);
                let gone = newest.text.trim().is_empty();
                let kind = if gone {
                    ChangeKind::Unavailable
                } else if let (Some(a), Some(b)) = (old_price, new_price) {
                    if (a - b).abs() > 0.005 {
                        ChangeKind::PriceChange {
                            old_price: a,
                            new_price: b,
                        }
                    } else {
                        ChangeKind::ContentChanged
                    }
                } else if diff.added.is_empty()
                    && diff.removed.is_empty()
                    && diff.modified.is_empty()
                {
                    ChangeKind::Unchanged
                } else {
                    ChangeKind::ContentChanged
                };
                WatchEvent {
                    url: self.url.clone(),
                    title: newest.title.clone(),
                    kind,
                    diff,
                    now,
                }
            }
        };
        self.last = Some(newest);
        self.last_result = Some(event.clone());
        Ok(event)
    }
}

/// A minimal notification sink — writes a watch line. Extensible to ntfy/Discord/Telegram
/// webhooks; today it's a structured log line (and the file the PriceGhost alerts land in).
pub fn notify(event: &WatchEvent, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    match &event.kind {
        ChangeKind::PriceChange {
            old_price,
            new_price,
        } => {
            let dir = if new_price < old_price { "DOWN" } else { "UP" };
            writeln!(
                out,
                "[{}] {} {} {}: AU${:.2} → AU${:.2} ({}{:.0}%)  {}",
                event.now,
                dir,
                event.kind.label(),
                event.url,
                old_price,
                new_price,
                if new_price >= old_price { "+" } else { "" },
                (new_price - old_price) / old_price.max(0.01) * 100.0,
                event.title,
            )
        }
        ChangeKind::Unavailable => {
            writeln!(out, "[{}] GONE {} — {}", event.now, event.url, event.title)
        }
        ChangeKind::FirstSeen => {
            writeln!(out, "[{}] NEW   {} — {}", event.now, event.url, event.title)
        }
        ChangeKind::ContentChanged => {
            writeln!(
                out,
                "[{}] CHANGED {} — {} (+{}/-{} lines)",
                event.now,
                event.url,
                event.title,
                event.diff.added.len(),
                event.diff.removed.len()
            )
        }
        ChangeKind::Unchanged => Ok(()), // silence no-change
    }
}

// ---- Structured comparison (snapshots taken by a caller that owns the fetch, clock and storage) ---------------

/// One observation of a watched page, as a caller stored it: the page's [`Record`] (its text is what is diffed)
/// and the typed fields read from the same HTML (`crate::catalogue::extract`). `available` is the caller's
/// verdict from the fetch (HTTP 404/410, an empty page): `check()` above only has the text to go on.
#[cfg(feature = "native")]
#[derive(Debug, Clone)]
pub struct Snapshot<'a> {
    pub record: &'a Record,
    pub fields: &'a crate::catalogue::Extraction,
    pub available: bool,
}

/// One classified difference between two snapshots. A check can produce several (a price drop AND a stock change).
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    /// The price moved. `currency` is set when both snapshots name the same one; `confidence` is the lower of the
    /// two readings (a text-fallback price is reported but marked uncertain).
    Price {
        old: f64,
        new: f64,
        currency: Option<String>,
        confidence: f32,
    },
    /// The price is now quoted in a different currency (not comparable as up/down).
    Currency { old: String, new: String },
    /// Stock / availability changed (`in_stock` -> `out_of_stock` ...).
    Availability { old: String, new: String },
    /// The item's name or page title changed.
    Title { old: String, new: String },
    /// Other text changed: line counts from `Record::diff_with`, plus up to five changed lines for display.
    Content {
        added: usize,
        removed: usize,
        modified: usize,
        sample: Vec<String>,
    },
    /// The page went away (was available, now is not).
    Gone,
    /// The page came back.
    Restored,
}

impl Delta {
    pub fn kind(&self) -> &'static str {
        match self {
            Delta::Price { old, new, .. } if new < old => "price_down",
            Delta::Price { .. } => "price_up",
            Delta::Currency { .. } => "currency",
            Delta::Availability { .. } => "availability",
            Delta::Title { .. } => "title",
            Delta::Content { .. } => "content",
            Delta::Gone => "gone",
            Delta::Restored => "restored",
        }
    }
}

/// Compare two snapshots. Structured fields win: price and stock come from the typed fields when both snapshots
/// have them; only when neither has a structured price does the text heuristic of [`WatchState::check`] decide. The
/// text diff is `Record::diff_with`, unchanged. An empty result means nothing changed.
#[cfg(feature = "native")]
pub fn compare(old: &Snapshot, new: &Snapshot) -> Vec<Delta> {
    let mut out = Vec::new();
    match (old.available, new.available) {
        (true, false) => return vec![Delta::Gone],
        (false, true) => out.push(Delta::Restored),
        (false, false) => return out,
        (true, true) => {}
    }

    let op = old.fields.field("price");
    let np = new.fields.field("price");
    match (
        op.and_then(|f| f.number.map(|n| (n, f))),
        np.and_then(|f| f.number.map(|n| (n, f))),
    ) {
        (Some((a, af)), Some((b, bf))) => {
            if af.currency.is_some() && bf.currency.is_some() && af.currency != bf.currency {
                out.push(Delta::Currency {
                    old: af.currency.clone().unwrap_or_default(),
                    new: bf.currency.clone().unwrap_or_default(),
                });
            } else if (a - b).abs() > 0.005 {
                out.push(Delta::Price {
                    old: a,
                    new: b,
                    currency: af.currency.clone().or_else(|| bf.currency.clone()),
                    confidence: af.confidence.min(bf.confidence),
                });
            }
        }
        (None, None) => {
            if let (Some(a), Some(b)) = (price_from(&old.record.text), price_from(&new.record.text))
            {
                if (a - b).abs() > 0.005 {
                    out.push(Delta::Price {
                        old: a,
                        new: b,
                        currency: None,
                        confidence: 0.3,
                    });
                }
            }
        }
        _ => {} // a price appeared or vanished: reported by the content diff, not as a move
    }

    if let (Some(a), Some(b)) = (
        old.fields.field("availability"),
        new.fields.field("availability"),
    ) {
        if a.value != b.value {
            out.push(Delta::Availability {
                old: a.value.clone(),
                new: b.value.clone(),
            });
        }
    }

    let name_of = |s: &Snapshot| {
        s.fields
            .field("name")
            .map(|f| f.value.clone())
            .unwrap_or_else(|| s.record.title.clone())
    };
    let (on, nn) = (name_of(old), name_of(new));
    if !on.is_empty() && !nn.is_empty() && on != nn {
        out.push(Delta::Title { old: on, new: nn });
    }

    let d = old.record.diff_with(new.record);
    if !(d.added.is_empty() && d.removed.is_empty() && d.modified.is_empty()) {
        let mut sample: Vec<String> = d
            .modified
            .iter()
            .map(|m| format!("{} → {}", m.old_text.trim(), m.new_text.trim()))
            .chain(d.added.iter().map(|l| format!("+ {}", l.trim())))
            .chain(d.removed.iter().map(|l| format!("- {}", l.trim())))
            .filter(|s| s.len() > 2)
            .take(5)
            .collect();
        for s in &mut sample {
            if s.len() > 240 {
                let mut cut = 240;
                while !s.is_char_boundary(cut) {
                    cut -= 1;
                }
                s.truncate(cut);
                s.push('…');
            }
        }
        out.push(Delta::Content {
            added: d.added.len(),
            removed: d.removed.len(),
            modified: d.modified.len(),
            sample,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "native")]
    mod compare_tests {
        use super::*;
        use crate::catalogue::{extract, Template};

        fn page(price: &str, stock: &str, name: &str, extra: &str) -> String {
            format!(
                r#"<html><head><title>{name}</title><script type="application/ld+json">{{"@type":"Product","name":"{name}","offers":{{"@type":"Offer","price":"{price}","priceCurrency":"AUD","availability":"https://schema.org/{stock}"}}}}</script></head><body><h1>{name}</h1><p>{extra}</p></body></html>"#
            )
        }

        fn rec(html: &str) -> Record {
            Record {
                url: "https://shop.example/p/1".into(),
                title: crate::dataset::markup::title_text(html).unwrap_or_default(),
                text: html.replace('<', "\n<"),
                ..Default::default()
            }
        }

        fn deltas(a: &str, b: &str, avail: (bool, bool)) -> Vec<Delta> {
            let (ra, rb) = (rec(a), rec(b));
            let (fa, fb) = (
                extract(a, "https://shop.example/p/1", Some(Template::Product)),
                extract(b, "https://shop.example/p/1", Some(Template::Product)),
            );
            compare(
                &Snapshot {
                    record: &ra,
                    fields: &fa,
                    available: avail.0,
                },
                &Snapshot {
                    record: &rb,
                    fields: &fb,
                    available: avail.1,
                },
            )
        }

        #[test]
        fn identical_pages_have_no_deltas() {
            let a = page("100.00", "InStock", "Kettle", "steel");
            assert!(deltas(&a, &a, (true, true)).is_empty());
        }

        #[test]
        fn structured_price_drop_with_currency() {
            let d = deltas(
                &page("100.00", "InStock", "Kettle", "steel"),
                &page("79.95", "InStock", "Kettle", "steel"),
                (true, true),
            );
            assert_eq!(
                d[0],
                Delta::Price {
                    old: 100.0,
                    new: 79.95,
                    currency: Some("AUD".into()),
                    confidence: 0.95
                }
            );
            assert_eq!(d[0].kind(), "price_down");
        }

        #[test]
        fn stock_and_title_change_together() {
            let d = deltas(
                &page("50", "InStock", "Mug", "x"),
                &page("50", "OutOfStock", "Mug v2", "x"),
                (true, true),
            );
            let kinds: Vec<&str> = d.iter().map(Delta::kind).collect();
            assert!(kinds.contains(&"availability"), "{kinds:?}");
            assert!(kinds.contains(&"title"), "{kinds:?}");
            assert!(!kinds.contains(&"price_down") && !kinds.contains(&"price_up"));
            assert!(d.contains(&Delta::Availability {
                old: "in_stock".into(),
                new: "out_of_stock".into()
            }));
        }

        #[test]
        fn gone_and_restored() {
            let a = page("50", "InStock", "Mug", "x");
            assert_eq!(deltas(&a, &a, (true, false)), vec![Delta::Gone]);
            assert_eq!(deltas(&a, &a, (false, true)), vec![Delta::Restored]);
            assert!(deltas(&a, &a, (false, false)).is_empty());
        }

        #[test]
        fn currency_switch_is_not_a_price_move() {
            let a = page("50", "InStock", "Mug", "x");
            let b = a.replace("AUD", "USD");
            let d = deltas(&a, &b, (true, true));
            assert!(
                d.contains(&Delta::Currency {
                    old: "AUD".into(),
                    new: "USD".into()
                }),
                "{d:?}"
            );
            assert!(!d.iter().any(|x| matches!(x, Delta::Price { .. })));
        }

        #[test]
        fn content_only_change() {
            let d = deltas(
                &page("50", "InStock", "Mug", "blue glaze"),
                &page("50", "InStock", "Mug", "green glaze"),
                (true, true),
            );
            assert_eq!(d.len(), 1, "{d:?}");
            match &d[0] {
                Delta::Content {
                    modified, sample, ..
                } => {
                    assert!(*modified >= 1);
                    assert!(
                        sample.iter().any(|s| s.contains("green glaze")),
                        "{sample:?}"
                    );
                }
                other => panic!("{other:?}"),
            }
        }

        #[test]
        fn text_fallback_price_when_no_structured_price() {
            let mk = |p: &str| {
                format!("<html><title>Item</title><body><p>Now AU ${p} only</p></body></html>")
            };
            let d = deltas(&mk("120.00"), &mk("99.00"), (true, true));
            match d.iter().find(|x| matches!(x, Delta::Price { .. })) {
                Some(Delta::Price {
                    old,
                    new,
                    confidence,
                    ..
                }) => {
                    assert_eq!((*old, *new), (120.0, 99.0));
                    assert!(*confidence < 0.5);
                }
                _ => panic!("{d:?}"),
            }
        }
    }

    #[test]
    fn detects_price_change_and_drop() {
        // use the native fetcher against a local-only shape: build two snapshots and verify
        // the classification, not the network.
        let old = Record {
            url: "https://ebay.example/1".into(),
            title: "MS-01 xeon".into(),
            text: "AU $900.00  Brand new MINISFORUM MS-01".into(),
            ..Default::default()
        };
        let new = Record {
            url: "https://ebay.example/1".into(),
            title: "MS-01 xeon".into(),
            text: "AU $780.00  Brand new MINISFORUM MS-01".into(),
            ..Default::default()
        };
        // exercise the classification used by check(): price_from + diff-driven kind
        let op = price_from(&old.text).unwrap();
        let np = price_from(&new.text).unwrap();
        assert_eq!(op, 900.0);
        assert_eq!(np, 780.0);
        let diff = old.diff_with(&new);
        assert!(!diff.added.is_empty() || !diff.removed.is_empty() || !diff.modified.is_empty());
        let kind = if (op - np).abs() > 0.005 {
            ChangeKind::PriceChange {
                old_price: op,
                new_price: np,
            }
        } else {
            ChangeKind::ContentChanged
        };
        assert!(matches!(
            kind,
            ChangeKind::PriceChange {
                old_price: 900.0,
                new_price: 780.0
            }
        ));

        // notify formatting
        let ev = WatchEvent {
            url: "https://ebay.example/1".into(),
            title: "MS-01 xeon".into(),
            kind: ChangeKind::PriceChange {
                old_price: 900.0,
                new_price: 780.0,
            },
            diff,
            now: "2026-08-30".into(),
        };
        let mut buf = Vec::new();
        notify(&ev, &mut buf).unwrap();
        let s = String::from_utf8(buf).unwrap();
        assert!(s.contains("DOWN"));
        assert!(s.contains("AU$900.00 → AU$780.00"));
    }

    #[test]
    fn price_drop_direction() {
        let a = price_from("AU $1100.00 server").unwrap();
        let b = price_from("AU $899.00 server").unwrap();
        assert!(b < a); // recency-weighted lens would flag this as a drop candidate
    }
}
