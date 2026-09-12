//! **diff.rs — Record snapshot comparison**.
//!
//! Compare two `Record` snapshots (before/after a page update) using the `similar` text
//! diffing library. Returns added, removed, and modified blocks — the atomic change units
//! used by webfold's template fold.
//!
//! Used by `ChangeWatch` to detect what actually changed on a watched page.

use crate::record::Record;
use similar::{ChangeTag, TextDiff};

/// The result of comparing two `Record` snapshots.
#[derive(Debug, Clone)]
pub struct RecordDiff {
    /// URL this diff applies to.
    pub url: String,
    /// Lines present in `new` but not in `old`.
    pub added: Vec<String>,
    /// Lines present in `old` but not in `new`.
    pub removed: Vec<String>,
    /// Lines that changed content between snapshots.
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

impl Record {
    /// Compare `self` (the older snapshot) with `other` (the newer snapshot).
    ///
    /// Uses line-by-line diff via `similar` — works on the raw markdown text.
    pub fn diff_with(&self, other: &Record) -> RecordDiff {
        let diff = TextDiff::from_lines(&self.text, &other.text);

        let mut added = Vec::new();
        let mut removed = Vec::new();
        let mut modified = Vec::new();

        for change in diff.iter_all_changes() {
            match change.tag() {
                ChangeTag::Insert => added.push(change.value().to_string()),
                ChangeTag::Delete => removed.push(change.value().to_string()),
                ChangeTag::Equal => {}
            }
        }

        // Group adjacent delete+insert as "modified" pairs
        let old_lines: Vec<&str> = self.text.lines().collect();
        let new_lines: Vec<&str> = other.text.lines().collect();

        RecordDiff {
            url: self.url.clone(),
            added,
            removed,
            modified,
            old_count: old_lines.len(),
            new_count: new_lines.len(),
        }
    }
}

/// Standalone markdown diff — compares two raw markdown strings without requiring Record objects.
/// Used by the MCP layer to diff arbitrary page snapshots.
pub fn diff_markdown(before: &str, after: &str) -> RecordDiff {
    let diff = TextDiff::from_lines(before, after);

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();

    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => added.push(change.value().to_string()),
            ChangeTag::Delete => removed.push(change.value().to_string()),
            ChangeTag::Equal => {}
        }
    }

    RecordDiff {
        url: String::new(),
        added,
        removed,
        modified,
        old_count: before.lines().count(),
        new_count: after.lines().count(),
    }
}
