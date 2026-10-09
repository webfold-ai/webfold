//! `webfold sink` — the extract4llm migration's lakehouse on-ramp (W1 of
//! `docs/REFINERY-PARITY-AND-MIGRATION.md`).
//!
//! Replaces `extract4llm/auspublic-core`'s `Sink` trait + `JsonlSink`/`ParquetSink`, and
//! `extract4llm/iceberg-sink`'s `IcebergSink`. Every sink writes the same 3-field "raw landing"
//! shape — `source`, `record` (opaque JSON payload), `extracted_at` — so downstream consumers
//! (`json_extract` on the lake, or a transform that unnests it) don't care which sink wrote it.
//!
//! Unlike the archived crates, [`SinkRecord`] carries `source`/`extracted_at` as explicit fields
//! instead of guessing them from `record`'s `source`/`portal`/`portal_label` keys at write time —
//! the caller (the extractor) knows its own provenance; a sink should not have to sniff for it.

pub mod iceberg;
pub mod jsonl;
pub mod parquet;
pub mod registry;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// One extracted record, in the shape every sink lands: provenance, payload, capture time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SinkRecord {
    pub source: String,
    pub record: serde_json::Value,
    pub extracted_at: DateTime<Utc>,
}

impl SinkRecord {
    /// Build a record stamped with the current time.
    pub fn new(source: impl Into<String>, record: serde_json::Value) -> Self {
        Self {
            source: source.into(),
            record,
            extracted_at: Utc::now(),
        }
    }
}

/// Where extracted records go. Records are [`SinkRecord`]s, not bare JSON — the sink never has
/// to infer provenance or capture time.
#[async_trait]
pub trait Sink: Send {
    /// Write one record. (Batch internally if it helps.)
    async fn write(&mut self, record: &SinkRecord) -> Result<()>;
    /// Flush + close.
    async fn finish(&mut self) -> Result<()>;
}

pub use registry::{open, SinkConfig, SinkKind};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sink_record_new_stamps_now() {
        let before = Utc::now();
        let r = SinkRecord::new("test-source", serde_json::json!({"a": 1}));
        let after = Utc::now();
        assert_eq!(r.source, "test-source");
        assert_eq!(r.record, serde_json::json!({"a": 1}));
        assert!(r.extracted_at >= before && r.extracted_at <= after);
    }
}
