//! **diff.rs — Record snapshot comparison**.
//!
//! Compare two `Record` snapshots (before/after a page update) using the `similar` text
//! diffing library. Returns added, removed, and modified blocks — the atomic change units
//! used by webfold's template fold.
//!
//! Every changed line is classified exactly once: a deletion and an insertion inside the same
//! run of non-equal ops are one `modified` pair, and only unpaired lines stay in `added` or
//! `removed`. So `added.len() + removed.len() + modified.len()` is the number of changed lines.
//!
//! Used by `ChangeWatch` to detect what actually changed on a watched page.

use crate::record::Record;
use similar::{ChangeTag, TextDiff};

/// The result of comparing two `Record` snapshots.
#[derive(Debug, Clone)]
pub struct RecordDiff {
    /// URL this diff applies to.
    pub url: String,
    /// Lines inserted into `new`: present in `new` only, and not paired with a deletion.
    pub added: Vec<String>,
    /// Lines dropped from `old`: present in `old` only, and not paired with an insertion.
    pub removed: Vec<String>,
    /// Lines replaced in place — a deletion paired with an insertion from the same run of
    /// non-equal ops, `old_text` from the old snapshot and `new_text` from the new one.
    pub modified: Vec<ChangedLine>,
    /// Line count in `old`.
    pub old_count: usize,
    /// Line count in `new`.
    pub new_count: usize,
}

/// A line that changed between snapshots.
#[derive(Debug, Clone)]
pub struct ChangedLine {
    pub old_text: String,
    pub new_text: String,
}

/// Emit the lines of one run of non-equal ops: pair deletions with insertions by position and
/// leave the longer side's remainder as pure insertions or deletions.
fn flush_run(
    deleted: &mut Vec<&str>,
    inserted: &mut Vec<&str>,
    added: &mut Vec<String>,
    removed: &mut Vec<String>,
    modified: &mut Vec<ChangedLine>,
) {
    let pairs = deleted.len().min(inserted.len());
    for (old_text, new_text) in deleted.drain(..pairs).zip(inserted.drain(..pairs)) {
        modified.push(ChangedLine {
            old_text: old_text.to_string(),
            new_text: new_text.to_string(),
        });
    }
    // `drain(..)` empties both sides: an unpaired line is reported once and must not be
    // carried into the next site.
    removed.extend(deleted.drain(..).map(|line| line.to_string()));
    added.extend(inserted.drain(..).map(|line| line.to_string()));
}

/// Split one `similar` change stream into inserted, deleted and replaced lines.
///
/// `similar` has already chosen the alignment, so this reads that alignment instead of running
/// a second matcher: it walks the change stream once, and each maximal run of non-equal changes
/// is a change site. Within a site the deletions and the insertions are paired by position, and
/// the order inside the site does not matter — an insertion emitted before its deletion still
/// pairs. An equal change closes the site, so a deletion and an insertion separated by
/// unchanged lines never pair; that is what keeps a moved line reported as an add plus a
/// remove rather than as a modification.
///
/// The stream is read through `iter_all_changes`, not `DiffOp::tag`: the latter is derived by
/// merging adjacent delete/insert ops (`as_tag_tuple`) and reports such a pair as `Replace`,
/// which loses the boundary between one site and the next.
///
/// Complexity: one pass over the `D` changed lines, then one pass over the `m` deleted and `n`
/// inserted lines of each site, so `O(D + m + n)` time and `O(m + n)` borrowed line slots in the
/// open site; both loops advance a monotonic index and close. The Myers alignment in `similar`
/// that produces the stream is `O(ND)` in `N` total and `D` changed lines, unchanged here.
fn classify<'a>(
    diff: &'a TextDiff<'a, 'a, 'a, str>,
) -> (Vec<String>, Vec<String>, Vec<ChangedLine>) {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    // Lines of the change site currently open; drained at every equal change and at the end.
    let mut site_deleted: Vec<&str> = Vec::new();
    let mut site_inserted: Vec<&str> = Vec::new();

    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Equal => flush_run(
                &mut site_deleted,
                &mut site_inserted,
                &mut added,
                &mut removed,
                &mut modified,
            ),
            ChangeTag::Delete => site_deleted.push(change.value()),
            ChangeTag::Insert => site_inserted.push(change.value()),
        }
    }
    flush_run(
        &mut site_deleted,
        &mut site_inserted,
        &mut added,
        &mut removed,
        &mut modified,
    );

    (added, removed, modified)
}

impl Record {
    /// Compare `self` (the older snapshot) with `other` (the newer snapshot).
    ///
    /// Uses line-by-line diff via `similar` — works on the raw markdown text — and classifies the
    /// alignment `similar` returns: adjacent deletions and insertions become `modified` pairs,
    /// and only the unpaired lines of each change site reach `added` or `removed`.
    pub fn diff_with(&self, other: &Record) -> RecordDiff {
        let diff = TextDiff::from_lines(&self.text, &other.text);
        let (added, removed, modified) = classify(&diff);

        RecordDiff {
            url: self.url.clone(),
            added,
            removed,
            modified,
            old_count: self.text.lines().count(),
            new_count: other.text.lines().count(),
        }
    }
}

/// Standalone markdown diff — compares two raw markdown strings without requiring Record objects.
/// Used by the MCP layer to diff arbitrary page snapshots.
///
/// Same alignment and classification as [`Record::diff_with`].
pub fn diff_markdown(before: &str, after: &str) -> RecordDiff {
    let diff = TextDiff::from_lines(before, after);
    let (added, removed, modified) = classify(&diff);

    RecordDiff {
        url: String::new(),
        added,
        removed,
        modified,
        old_count: before.lines().count(),
        new_count: after.lines().count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Record;

    fn pairs(modified: &[ChangedLine]) -> Vec<(String, String)> {
        modified
            .iter()
            .map(|c| (c.old_text.clone(), c.new_text.clone()))
            .collect()
    }

    /// The ledger counterexample: a one-line replacement is one `modified` pair, and it is
    /// reported once — not as an added line *and* a removed line *and* a pair.
    #[test]
    fn replacement_is_modified_not_add_plus_remove() {
        let old = Record {
            url: "https://example.test/p".into(),
            text: "old\n".into(),
            ..Default::default()
        };
        let new = Record {
            url: "https://example.test/p".into(),
            text: "new\n".into(),
            ..Default::default()
        };

        let d = old.diff_with(&new);
        assert_eq!(
            pairs(&d.modified),
            vec![("old\n".to_string(), "new\n".to_string())]
        );
        assert!(
            d.added.is_empty(),
            "paired insertion must not also be listed as added"
        );
        assert!(
            d.removed.is_empty(),
            "paired deletion must not also be listed as removed"
        );
        assert_eq!((d.old_count, d.new_count), (1, 1));
        assert_eq!(d.added.len() + d.removed.len() + d.modified.len(), 1);

        // Same input through the standalone entry point the MCP layer uses.
        let m = diff_markdown("old\n", "new\n");
        assert_eq!(
            pairs(&m.modified),
            vec![("old\n".to_string(), "new\n".to_string())]
        );
        assert!(m.added.is_empty() && m.removed.is_empty());
    }

    /// `similar` emits this pair of snapshots as `Insert(["c", "b"])`, `Equal(["a"])`,
    /// `Delete(["b", "c"])` — an insert immediately followed by a delete of different content.
    /// The equal line between them makes it a move, so nothing may pair.
    #[test]
    fn insert_then_delete_split_by_an_equal_line_stays_added_and_removed() {
        let d = diff_markdown("a\nb\nc\n", "c\nb\na\n");

        assert_eq!(d.added, vec!["c\n".to_string(), "b\n".to_string()]);
        assert_eq!(d.removed, vec!["b\n".to_string(), "c\n".to_string()]);
        assert!(
            d.modified.is_empty(),
            "a move is not a modification: separated by an equal line, the insert and the delete must not pair"
        );
    }

    /// A line that shares a prefix with its replacement is one `modified` pair carrying both
    /// texts — the alignment is line-wise, so the shared prefix does not split it into an
    /// insertion plus a deletion.
    #[test]
    fn modification_sharing_a_prefix_with_the_old_line_is_one_pair() {
        let d = diff_markdown("Total: $10\nItems: 3\n", "Total: $12\nItems: 3\n");

        assert_eq!(
            pairs(&d.modified),
            vec![("Total: $10\n".to_string(), "Total: $12\n".to_string())]
        );
        assert!(d.added.is_empty() && d.removed.is_empty());
        assert_eq!((d.old_count, d.new_count), (2, 2));
    }

    /// Two independent change sites separated by an unchanged line: each pairs on its own, in
    /// document order, and the equal line joins neither site.
    #[test]
    fn equal_lines_interleaved_with_changes_do_not_merge_sites() {
        let d = diff_markdown("a\nX\nb\nY\nc\n", "a\nX2\nb\nY2\nc\n");

        assert_eq!(
            pairs(&d.modified),
            vec![
                ("X\n".to_string(), "X2\n".to_string()),
                ("Y\n".to_string(), "Y2\n".to_string()),
            ]
        );
        assert!(d.added.is_empty() && d.removed.is_empty());
        assert_eq!((d.old_count, d.new_count), (5, 5));

        // An insertion between two equal lines stays a pure insertion.
        let e = diff_markdown("x\nKEEP\n", "x\nKEEP\nINSERTED\n");
        assert_eq!(e.added, vec!["INSERTED\n".to_string()]);
        assert!(e.removed.is_empty() && e.modified.is_empty());

        // The tail line replaced in place is a modification, not an insertion: the site has a
        // deletion and an insertion with no equal line between them.
        let f = diff_markdown("x\nKEEP\ny\n", "x\nKEEP\nINSERTED\n");
        assert_eq!(
            pairs(&f.modified),
            vec![("y\n".to_string(), "INSERTED\n".to_string())]
        );
        assert!(f.added.is_empty() && f.removed.is_empty());
    }

    /// A change site wider on the new side keeps the surplus as a pure insertion, and one wider
    /// on the old side keeps the surplus as a pure deletion.
    #[test]
    fn unpaired_surplus_stays_pure_added_and_removed() {
        let wider = diff_markdown("head\nold1\nold2\ntail\n", "head\nnew0\nnew1\nnew2\ntail\n");
        assert_eq!(
            pairs(&wider.modified),
            vec![
                ("old1\n".to_string(), "new0\n".to_string()),
                ("old2\n".to_string(), "new1\n".to_string()),
            ]
        );
        assert_eq!(wider.added, vec!["new2\n".to_string()]);
        assert!(wider.removed.is_empty());

        let narrower = diff_markdown("head\nold1\nold2\nold3\ntail\n", "head\nnew0\nnew1\ntail\n");
        assert_eq!(
            pairs(&narrower.modified),
            vec![
                ("old1\n".to_string(), "new0\n".to_string()),
                ("old2\n".to_string(), "new1\n".to_string()),
            ]
        );
        assert!(narrower.added.is_empty());
        assert_eq!(narrower.removed, vec!["old3\n".to_string()]);
    }

    /// `diff_markdown`'s advertised fields, pinned end to end for a site carrying both an
    /// insertion and a deletion in one op (`DiffTag::Replace`).
    #[test]
    fn diff_markdown_reports_a_replaced_line_in_every_advertised_field() {
        let d = diff_markdown("head\nold1\nold2\ntail\n", "head\nnew0\nnew1\ntail\n");

        assert_eq!(d.url, "");
        assert!(d.added.is_empty());
        assert!(d.removed.is_empty());
        assert_eq!(
            pairs(&d.modified),
            vec![
                ("old1\n".to_string(), "new0\n".to_string()),
                ("old2\n".to_string(), "new1\n".to_string()),
            ]
        );
        assert_eq!((d.old_count, d.new_count), (4, 4));
    }

    /// Identical snapshots produce nothing to report through any field.
    #[test]
    fn identical_snapshots_report_no_change() {
        let old = Record {
            url: "https://example.test/p".into(),
            text: "one\ntwo\n".into(),
            ..Default::default()
        };
        let d = old.diff_with(&old);
        assert!(d.added.is_empty() && d.removed.is_empty() && d.modified.is_empty());
        assert_eq!((d.old_count, d.new_count), (2, 2));
    }
}
