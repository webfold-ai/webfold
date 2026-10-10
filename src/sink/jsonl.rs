//! Newline-delimited JSON sink — moved from `extract4llm/auspublic-core`'s `JsonlSink` as-is
//! (same streaming-writer shape; `write` takes a [`super::SinkRecord`] instead of a bare
//! `serde_json::Value`).

use super::{Sink, SinkRecord};
use anyhow::{Context, Result};
use async_trait::async_trait;

/// Newline-delimited JSON to a writer (file or stdout). Streams; no buffering of the whole set.
pub struct JsonlSink<W: tokio::io::AsyncWrite + Unpin + Send> {
    w: W,
    n: u64,
}

impl JsonlSink<tokio::fs::File> {
    pub async fn create(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let f = tokio::fs::File::create(path.as_ref())
            .await
            .with_context(|| format!("creating {}", path.as_ref().display()))?;
        Ok(Self { w: f, n: 0 })
    }
}

impl<W: tokio::io::AsyncWrite + Unpin + Send> JsonlSink<W> {
    pub fn new(w: W) -> Self {
        Self { w, n: 0 }
    }
    #[must_use]
    pub fn count(&self) -> u64 {
        self.n
    }
}

#[async_trait]
impl<W: tokio::io::AsyncWrite + Unpin + Send> Sink for JsonlSink<W> {
    async fn write(&mut self, record: &SinkRecord) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        let mut line = serde_json::to_vec(record).context("serialising record")?;
        line.push(b'\n');
        self.w.write_all(&line).await.context("writing record")?;
        self.n += 1;
        Ok(())
    }
    async fn finish(&mut self) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        self.w.flush().await.context("flushing sink")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    /// Paired fixture: write 100 records, assert file line count, parse each line, assert
    /// content equality against the record it came from.
    #[tokio::test]
    async fn writes_100_records_and_round_trips_content() {
        let dir =
            std::env::temp_dir().join(format!("webfold-jsonl-sink-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("records.jsonl");

        let records: Vec<SinkRecord> = (0..100)
            .map(|i| SinkRecord::new(format!("source-{i}"), serde_json::json!({"i": i})))
            .collect();

        let mut sink = JsonlSink::create(&path).await.unwrap();
        for r in &records {
            sink.write(r).await.unwrap();
        }
        sink.finish().await.unwrap();
        assert_eq!(sink.count(), 100);

        let file = std::fs::File::open(&path).unwrap();
        let lines: Vec<String> = BufReader::new(file)
            .lines()
            .collect::<std::io::Result<_>>()
            .unwrap();
        assert_eq!(
            lines.len(),
            100,
            "file line count must match records written"
        );

        for (line, expected) in lines.iter().zip(&records) {
            let parsed: SinkRecord = serde_json::from_str(line).unwrap();
            assert_eq!(&parsed, expected);
        }

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn finish_flushes_without_error_on_empty_sink() {
        let dir = std::env::temp_dir().join(format!(
            "webfold-jsonl-sink-empty-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("empty.jsonl");
        let mut sink = JsonlSink::create(&path).await.unwrap();
        sink.finish().await.unwrap();
        assert_eq!(sink.count(), 0);
        assert_eq!(std::fs::read(&path).unwrap().len(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }
}
