//! Dataset discovery: schema.org/Dataset harvesting from captured pages, the harvested-record
//! archive, and federated search over it and corpusforge. See `docs/DATASETS.md`.
//!
//! The record shape is catalog schema v1, shared with corpusforge (see [`record`]).

pub mod markup;
pub mod record;
pub mod schema_org;
pub mod search;
pub mod store;
pub mod url;

pub use record::DatasetRecord;
pub use schema_org::{extract_datasets, ExtractReport, Extraction, PageCapture};
pub use store::DatasetStore;
pub use url::google_dataset_search_url;
