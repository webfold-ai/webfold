//! `SinkKind` + `SinkConfig` — the CLI-facing sink dispatch table.

use super::{iceberg::IcebergSink, jsonl::JsonlSink, parquet::ParquetSink, Sink};
use anyhow::{bail, Result};
use std::path::PathBuf;

/// The three sink backends this wave lands. See
/// `docs/REFINERY-PARITY-AND-MIGRATION.md` §2.1 for the parity mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkKind {
    Jsonl,
    Parquet,
    Iceberg,
}

impl SinkKind {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            SinkKind::Jsonl => "jsonl",
            SinkKind::Parquet => "parquet",
            SinkKind::Iceberg => "iceberg",
        }
    }

    /// Parse a CLI-supplied kind string (`jsonl`, `parquet`, `iceberg`).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "jsonl" => Some(SinkKind::Jsonl),
            "parquet" => Some(SinkKind::Parquet),
            "iceberg" => Some(SinkKind::Iceberg),
            _ => None,
        }
    }
}

/// Construction parameters for one sink instance.
pub enum SinkConfig {
    Jsonl { path: PathBuf },
    Parquet { path: PathBuf },
    Iceberg(super::iceberg::IcebergSinkConfig),
}

impl SinkConfig {
    #[must_use]
    pub fn kind(&self) -> SinkKind {
        match self {
            SinkConfig::Jsonl { .. } => SinkKind::Jsonl,
            SinkConfig::Parquet { .. } => SinkKind::Parquet,
            SinkConfig::Iceberg(_) => SinkKind::Iceberg,
        }
    }
}

/// Open the sink named by `config`, ready for [`Sink::write`].
pub async fn open(config: SinkConfig) -> Result<Box<dyn Sink>> {
    match config {
        SinkConfig::Jsonl { path } => {
            let sink = JsonlSink::create(&path).await?;
            Ok(Box::new(sink))
        }
        SinkConfig::Parquet { path } => {
            if path.as_os_str().is_empty() {
                bail!("parquet sink: empty path");
            }
            Ok(Box::new(ParquetSink::create(path)))
        }
        SinkConfig::Iceberg(cfg) => Ok(Box::new(IcebergSink::new(cfg))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sink_kind_name_and_parse_round_trip() {
        for kind in [SinkKind::Jsonl, SinkKind::Parquet, SinkKind::Iceberg] {
            assert_eq!(SinkKind::parse(kind.name()), Some(kind));
        }
        assert_eq!(SinkKind::parse("nonsense"), None);
    }

    #[test]
    fn sink_config_kind_matches_variant() {
        assert_eq!(
            SinkConfig::Jsonl {
                path: PathBuf::from("x")
            }
            .kind(),
            SinkKind::Jsonl
        );
        assert_eq!(
            SinkConfig::Parquet {
                path: PathBuf::from("x")
            }
            .kind(),
            SinkKind::Parquet
        );
    }
}
