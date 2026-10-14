//! The **lakehouse on-ramp** — moved from `extract4llm/iceberg-sink` verbatim (same
//! [`IcebergSinkConfig::new`] / [`IcebergSinkConfig::for_tenant`] public API). Writes the same
//! 3-column "raw landing" table the [`super::parquet::ParquetSink`] does — `record` (the
//! record's JSON payload as text), `source`, `extracted_at` (RFC-3339) — via an Apache Iceberg
//! table through a Lakekeeper-style **Iceberg REST catalog**, no manual `cp`/`aws s3 cp` +
//! register dance.
//!
//! The sink buffers the run, then on [`Sink::finish`]: connects to the REST catalog, creates the
//! namespace tree if needed, loads-or-creates the table, writes one Parquet data file, and
//! commits a `fast_append` snapshot. (For ABR/GNAF-scale a flush-every-N-rows mode is a TODO;
//! harvest-sized inputs — KB-hundreds-of-MB — are one batch.)
//!
//! **Per-tenant ETL**: [`IcebergSinkConfig::for_tenant`] points the write at warehouse
//! `tenants`, namespace `t_<id>.raw` — the per-tenant landing zone from `lakehouse-deploy`'s
//! `TENANCY.md`.
//!
//! Status: built against `iceberg-rust` 0.9 + Lakekeeper's Iceberg REST catalog API. The control
//! flow is exercised by unit tests (config construction, the per-tenant mapping); the actual
//! catalog/storage round-trip needs a live Lakekeeper + object store to validate — **BLOCKED on
//! a live Lakekeeper instance**, per this wave's gate (`docs/REFINERY-PARITY-AND-MIGRATION.md`
//! wave W1). See `lakehouse-deploy` (`docker compose up -d`, then point `--catalog-uri` at
//! `:8181/catalog`) to exercise it live.

use super::{Sink, SinkRecord};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

use arrow_array::{ArrayRef, RecordBatch, StringArray};
use iceberg::spec::{DataFileFormat, NestedField, PrimitiveType, Schema, Type};
use iceberg::transaction::{ApplyTransactionAction, Transaction};
use iceberg::writer::base_writer::data_file_writer::DataFileWriterBuilder;
use iceberg::writer::file_writer::location_generator::{
    DefaultFileNameGenerator, DefaultLocationGenerator,
};
use iceberg::writer::file_writer::rolling_writer::RollingFileWriterBuilder;
use iceberg::writer::file_writer::ParquetWriterBuilder;
use iceberg::writer::{IcebergWriter, IcebergWriterBuilder};
use iceberg::{Catalog, CatalogBuilder, NamespaceIdent, TableCreation, TableIdent};
use iceberg_catalog_rest::RestCatalogBuilder;
use parquet::file::properties::WriterProperties;

/// Where (and how) an [`IcebergSink`] writes.
#[derive(Debug, Clone)]
pub struct IcebergSinkConfig {
    /// The Iceberg REST catalog base URL — e.g. `http://lakekeeper:8181/catalog`.
    pub catalog_uri: String,
    /// The warehouse name — `tascloud` (the shared lake) or `tenants` (per-customer), or a
    /// tenant's dedicated warehouse.
    pub warehouse: String,
    /// The namespace, as path components — e.g. `["t_acme", "raw"]` or `["ontology"]`. Created
    /// top-down if it doesn't exist.
    pub namespace: Vec<String>,
    /// The table name within the namespace.
    pub table: String,
    /// Extra catalog properties passed through to the REST catalog / its storage layer — e.g.
    /// `s3.endpoint`, `s3.access-key-id`, `s3.secret-access-key`, `s3.region`,
    /// `s3.path-style-access`, `prefix`. (Lakekeeper-managed warehouses usually vend storage
    /// creds, so this is often empty.)
    pub props: HashMap<String, String>,
}

impl IcebergSinkConfig {
    /// Build from a dotted namespace path (`"ontology"` or `"t_acme.raw"`) + table name.
    #[must_use]
    pub fn new(
        catalog_uri: impl Into<String>,
        warehouse: impl Into<String>,
        namespace_dotted: &str,
        table: impl Into<String>,
        props: HashMap<String, String>,
    ) -> Self {
        Self {
            catalog_uri: catalog_uri.into(),
            warehouse: warehouse.into(),
            namespace: namespace_dotted
                .split('.')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            table: table.into(),
            props,
        }
    }

    /// Per-tenant landing zone: warehouse `tenants`, namespace `t_<tenant_id>.raw`. The
    /// `provision-tenant.sh` script in `lakehouse-deploy` creates that namespace; this points
    /// the harvest at it.
    #[must_use]
    pub fn for_tenant(
        catalog_uri: impl Into<String>,
        tenant_id: &str,
        table: impl Into<String>,
        props: HashMap<String, String>,
    ) -> Self {
        Self {
            catalog_uri: catalog_uri.into(),
            warehouse: "tenants".to_owned(),
            namespace: vec![format!("t_{tenant_id}"), "raw".to_owned()],
            table: table.into(),
            props,
        }
    }

    fn catalog_props(&self) -> HashMap<String, String> {
        let mut p = self.props.clone();
        p.insert("uri".to_owned(), self.catalog_uri.clone());
        p.insert("warehouse".to_owned(), self.warehouse.clone());
        p
    }
}

/// Writes harvested records to an Iceberg table via a REST catalog. Buffers until
/// [`Sink::finish`].
pub struct IcebergSink {
    cfg: IcebergSinkConfig,
    buffered: Vec<SinkRecord>,
}

impl IcebergSink {
    #[must_use]
    pub fn new(cfg: IcebergSinkConfig) -> Self {
        Self {
            cfg,
            buffered: Vec::new(),
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.buffered.len()
    }

    async fn flush(&mut self) -> Result<()> {
        let cfg = &self.cfg;
        if cfg.catalog_uri.is_empty() {
            return Err(anyhow!("iceberg sink: empty catalog_uri"));
        }
        // 1. connect to the REST catalog.
        let catalog = RestCatalogBuilder::default()
            .load("webfold", cfg.catalog_props())
            .await
            .map_err(|e| {
                anyhow!(
                    "connecting to Iceberg REST catalog at {}: {e}",
                    cfg.catalog_uri
                )
            })?;

        // 2. ensure the namespace tree (top-down — some catalogs won't auto-create parents).
        if cfg.namespace.is_empty() {
            return Err(anyhow!("iceberg sink: empty namespace"));
        }
        let mut acc: Vec<String> = Vec::new();
        for part in &cfg.namespace {
            acc.push(part.clone());
            let ns = NamespaceIdent::from_vec(acc.clone())
                .map_err(|e| anyhow!("bad namespace {acc:?}: {e}"))?;
            match catalog.namespace_exists(&ns).await {
                Ok(true) => {}
                Ok(false) => catalog
                    .create_namespace(&ns, HashMap::new())
                    .await
                    .map(|_| ())
                    .map_err(|e| anyhow!("creating namespace {acc:?}: {e}"))?,
                Err(e) => return Err(anyhow!("checking namespace {acc:?}: {e}")),
            }
        }
        let ns = NamespaceIdent::from_vec(cfg.namespace.clone())
            .map_err(|e| anyhow!("bad namespace {:?}: {e}", cfg.namespace))?;

        // 3. the 3-column "raw landing" schema.
        let schema = Schema::builder()
            .with_schema_id(0)
            .with_fields(vec![
                NestedField::required(1, "record", Type::Primitive(PrimitiveType::String)).into(),
                NestedField::required(2, "source", Type::Primitive(PrimitiveType::String)).into(),
                NestedField::required(3, "extracted_at", Type::Primitive(PrimitiveType::String))
                    .into(),
            ])
            .build()
            .map_err(|e| anyhow!("building iceberg landing schema: {e}"))?;

        // 4. load or create the table.
        let tid = TableIdent::new(ns.clone(), cfg.table.clone());
        let table = match catalog.table_exists(&tid).await {
            Ok(true) => catalog
                .load_table(&tid)
                .await
                .map_err(|e| anyhow!("loading table {}: {e}", cfg.table))?,
            Ok(false) => {
                let creation = TableCreation::builder()
                    .name(cfg.table.clone())
                    .schema(schema)
                    .build();
                catalog.create_table(&ns, creation).await.map_err(|e| {
                    anyhow!(
                        "creating table {}.{}: {e}",
                        cfg.namespace.join("."),
                        cfg.table
                    )
                })?
            }
            Err(e) => return Err(anyhow!("checking table {}: {e}", cfg.table)),
        };
        let table_schema = table.metadata().current_schema().clone();

        // Partitioned targets need a partitioning writer, which this sink does not build. The
        // unpartitioned writer would write data files with no partition values.
        let partition_fields = table.metadata().default_partition_spec().fields();
        if !partition_fields.is_empty() {
            return Err(anyhow!(
                "table {}.{} is partitioned; this sink only writes unpartitioned tables",
                cfg.namespace.join("."),
                cfg.table
            ));
        }

        // The record batch below is positional: its arrays are record, source, extracted_at in
        // that order. If the existing table has the same types in another order, RecordBatch
        // accepts the batch and the values land in the wrong columns. Refuse instead.
        let landing_columns = ["record", "source", "extracted_at"];
        let fields = table_schema.as_struct().fields();
        let layout_ok = fields.len() == landing_columns.len()
            && fields.iter().zip(landing_columns).all(|(f, name)| {
                f.name == name && *f.field_type == Type::Primitive(PrimitiveType::String)
            });
        if !layout_ok {
            return Err(anyhow!(
                "table {}.{} does not match the landing layout (record, source, extracted_at, all string) in that order; refusing to write positionally",
                cfg.namespace.join("."),
                cfg.table
            ));
        }

        // 5. build the Arrow record batch (the Arrow schema carries the iceberg field-id
        //    metadata).
        let arrow_schema = Arc::new(
            iceberg::arrow::schema_to_arrow_schema(&table_schema)
                .map_err(|e| anyhow!("iceberg→arrow schema: {e}"))?,
        );
        let n = self.buffered.len();
        let mut records: Vec<String> = Vec::with_capacity(n);
        let mut sources: Vec<String> = Vec::with_capacity(n);
        let mut ats: Vec<String> = Vec::with_capacity(n);
        for r in &self.buffered {
            records.push(serde_json::to_string(&r.record).unwrap_or_default());
            sources.push(r.source.clone());
            ats.push(r.extracted_at.to_rfc3339());
        }
        let batch = RecordBatch::try_new(
            arrow_schema,
            vec![
                Arc::new(StringArray::from(records)) as ArrayRef,
                Arc::new(StringArray::from(sources)) as ArrayRef,
                Arc::new(StringArray::from(ats)) as ArrayRef,
            ],
        )
        .map_err(|e| anyhow!("building arrow record batch: {e}"))?;

        // 6. write a Parquet data file.
        let parquet_builder =
            ParquetWriterBuilder::new(WriterProperties::builder().build(), table_schema);
        let location_gen = DefaultLocationGenerator::new(table.metadata().clone())
            .map_err(|e| anyhow!("iceberg location generator: {e}"))?;
        // A fresh counter on every run would reuse `data-0` for the next append and overwrite a
        // file that earlier snapshots still reference. A per-write UUID prefix keeps names unique.
        let file_name_gen = DefaultFileNameGenerator::new(
            format!("data-{}", uuid::Uuid::new_v4()),
            None,
            DataFileFormat::Parquet,
        );
        let rolling = RollingFileWriterBuilder::new_with_default_file_size(
            parquet_builder,
            table.file_io().clone(),
            location_gen,
            file_name_gen,
        );
        let mut writer = DataFileWriterBuilder::new(rolling)
            .build(None)
            .await
            .map_err(|e| anyhow!("building iceberg data-file writer: {e}"))?;
        writer
            .write(batch)
            .await
            .map_err(|e| anyhow!("writing the record batch: {e}"))?;
        let data_files = writer
            .close()
            .await
            .map_err(|e| anyhow!("closing the data-file writer: {e}"))?;

        // 7. commit a fast-append snapshot.
        let tx = Transaction::new(&table);
        let action = tx.fast_append().add_data_files(data_files);
        let tx = action
            .apply(tx)
            .map_err(|e| anyhow!("staging the fast-append: {e}"))?;
        tx.commit(&catalog).await.map_err(|e| {
            anyhow!(
                "committing the append to {}.{}: {e}",
                cfg.namespace.join("."),
                cfg.table
            )
        })?;

        self.buffered.clear();
        Ok(())
    }
}

#[async_trait]
impl Sink for IcebergSink {
    async fn write(&mut self, record: &SinkRecord) -> Result<()> {
        self.buffered.push(record.clone());
        Ok(())
    }
    async fn finish(&mut self) -> Result<()> {
        if self.buffered.is_empty() {
            return Ok(());
        }
        self.flush().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_splits_on_dots() {
        let c = IcebergSinkConfig::new(
            "http://lk:8181/catalog",
            "tenants",
            "t_acme.raw",
            "ckan_datasets",
            HashMap::new(),
        );
        assert_eq!(c.namespace, vec!["t_acme", "raw"]);
        assert_eq!(c.warehouse, "tenants");
        assert_eq!(c.table, "ckan_datasets");
        // single-level + trailing/empty components tolerated
        let c2 = IcebergSinkConfig::new("u", "tascloud", " ontology . ", "place", HashMap::new());
        assert_eq!(c2.namespace, vec!["ontology"]);
    }

    #[test]
    fn for_tenant_maps_to_raw_zone() {
        let c = IcebergSinkConfig::for_tenant(
            "http://lk:8181/catalog",
            "acme-corp",
            "uploads_csv",
            HashMap::new(),
        );
        assert_eq!(c.warehouse, "tenants");
        assert_eq!(c.namespace, vec!["t_acme-corp", "raw"]);
        assert_eq!(c.table, "uploads_csv");
    }

    #[test]
    fn catalog_props_inject_uri_and_warehouse() {
        let mut props = HashMap::new();
        props.insert("s3.endpoint".to_owned(), "http://seaweedfs:8333".to_owned());
        let c = IcebergSinkConfig::new(
            "http://lk:8181/catalog",
            "tascloud",
            "ontology",
            "place",
            props,
        );
        let p = c.catalog_props();
        assert_eq!(
            p.get("uri").map(String::as_str),
            Some("http://lk:8181/catalog")
        );
        assert_eq!(p.get("warehouse").map(String::as_str), Some("tascloud"));
        assert_eq!(
            p.get("s3.endpoint").map(String::as_str),
            Some("http://seaweedfs:8333")
        );
    }

    #[tokio::test]
    async fn finish_is_a_noop_when_empty() {
        let mut s = IcebergSink::new(IcebergSinkConfig::new(
            "http://unreachable.test/catalog",
            "w",
            "ns",
            "t",
            HashMap::new(),
        ));
        // no records buffered → finish must NOT try to connect
        s.finish().await.unwrap();
        assert_eq!(s.count(), 0);
    }

    #[tokio::test]
    async fn flush_rejects_empty_catalog_uri_before_connecting() {
        // BLOCKED on a live Lakekeeper for the full round-trip (see module docs); this exercises
        // only the control-flow guard that must fire before any network attempt.
        let mut s = IcebergSink::new(IcebergSinkConfig::new(
            "",
            "tenants",
            "t_acme.raw",
            "t",
            HashMap::new(),
        ));
        s.write(&SinkRecord::new("src", serde_json::json!({"a": 1})))
            .await
            .unwrap();
        let err = s
            .finish()
            .await
            .expect_err("empty catalog_uri must be rejected");
        assert!(
            format!("{err:#}").contains("empty catalog_uri"),
            "got: {err:#}"
        );
    }
}
