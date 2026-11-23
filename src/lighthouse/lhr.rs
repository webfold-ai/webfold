//! The result of a run, and its JSON in Lighthouse's shape (`lhr`). This file owns everything here.

use super::{AuditResult, Settings};

/// One category's score and the audits it is made of.
#[derive(Debug, Clone)]
pub struct CategoryResult {
    pub id: &'static str,
    pub title: &'static str,
    /// 0.0 to 1.0; `None` when no weighted audit produced a score.
    pub score: Option<f64>,
}

/// The result of auditing one page.
#[derive(Debug, Clone)]
pub struct Lhr {
    pub requested_url: String,
    pub final_url: String,
    pub fetch_time: String,
    pub settings: Settings,
    pub audits: Vec<AuditResult>,
    pub categories: Vec<CategoryResult>,
    /// Problems with the run as a whole.
    pub run_warnings: Vec<String>,
    pub runtime_error: Option<String>,
    pub total_ms: u64,
}

/// The result as Lighthouse's JSON (`lighthouseVersion`, `requestedUrl`, `finalDisplayedUrl`,
/// `audits`, `categories`, `categoryGroups`, `configSettings`, `timing`, ...), with
/// `"webfoldVersion"` added and every modelled audit marked.
pub fn to_json(lhr: &Lhr) -> serde_json::Value {
    let _ = lhr;
    serde_json::Value::Null
}
