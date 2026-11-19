//! Native bridge to spbench (sang-codspeed).
//!
//! Emits structured benchmark results in the spbench JSON layout. Incumbent baselines are
//! either measured (`baseline_wall_time_ns`, which yields a speedup) or asserted
//! (`asserted_baseline_wall_time_ns`, shown but never turned into a ratio).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkEntry {
    pub name: String,
    pub category: String,
    pub wall_time_ns: u64,
    pub memory_rss_bytes: u64,
    pub operations_count: u64,
    pub throughput_ops_sec: f64,
    /// A baseline MEASURED on the same machine in the same run. Only this field feeds
    /// `speedup_factor`.
    pub baseline_wall_time_ns: Option<u64>,
    pub speedup_factor: Option<f64>,
    /// A hand-typed incumbent figure that was never measured. Recorded for transparency,
    /// labelled ASSERTED in every report, and never used to compute a ratio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asserted_baseline_wall_time_ns: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpbenchReport {
    pub version: u32,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub git_commit: String,
    pub environment: String,
    pub benchmarks: Vec<BenchmarkEntry>,
    pub metadata: HashMap<String, String>,
}

impl SpbenchReport {
    pub fn new(git_commit: &str) -> Self {
        Self {
            version: 1,
            timestamp: chrono::Utc::now(),
            git_commit: git_commit.to_string(),
            environment: std::env::var("CI")
                .map(|_| "ci".into())
                .unwrap_or("local".into()),
            benchmarks: Vec::new(),
            metadata: HashMap::new(),
        }
    }

    pub fn add_benchmark(&mut self, mut entry: BenchmarkEntry) {
        if let Some(base_time) = entry.baseline_wall_time_ns {
            if entry.wall_time_ns > 0 {
                entry.speedup_factor = Some(base_time as f64 / entry.wall_time_ns as f64);
            }
        }
        self.benchmarks.push(entry);
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        crate::fsutil::write_atomic(path, json.as_bytes())?;
        Ok(())
    }
}
