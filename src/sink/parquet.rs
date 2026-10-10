//! Parquet **"raw landing"** sink — moved from `extract4llm/auspublic-core`'s `ParquetSink`.
//! Writes a 3-column, Snappy-compressed file: `record` (the record's JSON payload as text),
//! `source` (the [`super::SinkRecord::source`] provenance label), `extracted_at` (RFC-3339,
//! taken from [`super::SinkRecord::extracted_at`] rather than the write-time clock, so a
//! re-flush doesn't change historical timestamps). Schema-agnostic on the `record` column on
//! purpose — every extractor's payloads vary, so the JSON goes in whole and the downstream
//! Iceberg table `json_extract`s from it (or a transform unnests it).
//!
//! Buffers the whole set and writes **one row group** on [`Sink::finish`] — fine for
//! harvest-sized inputs (KB-MB); for ABR/GNAF-scale, flush every N rows into separate row
//! groups (TODO, tracked with the same note in the archived crate).

use super::{Sink, SinkRecord};
use anyhow::{Context, Result};
use async_trait::async_trait;

pub struct ParquetSink {
    path: std::path::PathBuf,
    buffered: Vec<SinkRecord>,
}

impl ParquetSink {
    /// `path` = the `.parquet` file to write (Parquet isn't a stream format — no stdout option).
    pub fn create(path: impl Into<std::path::PathBuf>) -> Self {
        Self {
            path: path.into(),
            buffered: Vec::new(),
        }
    }
    #[must_use]
    pub fn count(&self) -> usize {
        self.buffered.len()
    }
}

#[async_trait]
impl Sink for ParquetSink {
    async fn write(&mut self, record: &SinkRecord) -> Result<()> {
        self.buffered.push(record.clone());
        Ok(())
    }
    async fn finish(&mut self) -> Result<()> {
        use parquet::{
            basic::Compression,
            data_type::{ByteArray, ByteArrayType},
            file::{properties::WriterProperties, writer::SerializedFileWriter},
            schema::parser::parse_message_type,
        };
        let schema = std::sync::Arc::new(
            parse_message_type(
                "message landing { required binary record (UTF8); required binary source (UTF8); required binary extracted_at (UTF8); }",
            )
            .context("building the parquet landing schema")?,
        );
        let props = std::sync::Arc::new(
            WriterProperties::builder()
                .set_compression(Compression::SNAPPY)
                .build(),
        );
        let file = std::fs::File::create(&self.path)
            .with_context(|| format!("creating {}", self.path.display()))?;
        let mut writer =
            SerializedFileWriter::new(file, schema, props).context("opening the parquet writer")?;
        let records: Vec<ByteArray> = self
            .buffered
            .iter()
            .map(|r| {
                ByteArray::from(
                    serde_json::to_string(&r.record)
                        .unwrap_or_default()
                        .as_str(),
                )
            })
            .collect();
        let sources: Vec<ByteArray> = self
            .buffered
            .iter()
            .map(|r| ByteArray::from(r.source.as_str()))
            .collect();
        let ats: Vec<ByteArray> = self
            .buffered
            .iter()
            .map(|r| ByteArray::from(r.extracted_at.to_rfc3339().as_str()))
            .collect();
        let mut rg = writer
            .next_row_group()
            .context("starting the parquet row group")?;
        for batch in [&records, &sources, &ats] {
            let mut col = rg
                .next_column()
                .context("getting the next parquet column")?
                .ok_or_else(|| {
                    anyhow::anyhow!("parquet: ran out of columns before the schema's three")
                })?;
            col.typed::<ByteArrayType>()
                .write_batch(batch, None, None)
                .context("writing a parquet column")?;
            col.close().context("closing a parquet column")?;
        }
        rg.close().context("closing the parquet row group")?;
        writer.close().context("closing the parquet writer")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paired fixture: write 100 records, re-read, assert schema + content equality.
    #[tokio::test]
    async fn writes_100_records_and_round_trips_schema_and_content() {
        use parquet::file::reader::{FileReader, SerializedFileReader};
        use parquet::record::reader::RowIter;
        use parquet::record::RowAccessor;

        let dir =
            std::env::temp_dir().join(format!("webfold-parquet-sink-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("records.parquet");

        let records: Vec<SinkRecord> = (0..100)
            .map(|i| SinkRecord::new(format!("source-{i}"), serde_json::json!({"i": i})))
            .collect();

        let mut sink = ParquetSink::create(&path);
        for r in &records {
            sink.write(r).await.unwrap();
        }
        sink.finish().await.unwrap();
        assert_eq!(sink.count(), 100);

        let file = std::fs::File::open(&path).unwrap();
        let reader = SerializedFileReader::new(file).unwrap();

        let schema = reader.metadata().file_metadata().schema();
        let field_names: Vec<&str> = schema.get_fields().iter().map(|f| f.name()).collect();
        assert_eq!(field_names, vec!["record", "source", "extracted_at"]);
        assert_eq!(reader.metadata().file_metadata().num_rows(), 100);

        let iter = RowIter::from_file_into(Box::new(reader));
        let mut rows: Vec<(String, String, String)> = Vec::new();
        for row in iter {
            let row = row.unwrap();
            let record = row.get_string(0).unwrap().clone();
            let source = row.get_string(1).unwrap().clone();
            let extracted_at = row.get_string(2).unwrap().clone();
            rows.push((record, source, extracted_at));
        }
        assert_eq!(rows.len(), 100);
        for (row, expected) in rows.iter().zip(&records) {
            let parsed_record: serde_json::Value = serde_json::from_str(&row.0).unwrap();
            assert_eq!(parsed_record, expected.record);
            assert_eq!(row.1, expected.source);
            assert_eq!(row.2, expected.extracted_at.to_rfc3339());
        }

        std::fs::remove_dir_all(&dir).ok();
    }
}
