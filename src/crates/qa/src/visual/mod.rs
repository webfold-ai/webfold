pub mod baseline;
pub mod color;
pub mod diff;
pub mod regions;
pub mod ssim;

pub use baseline::{
    BaselineError, BaselineKey, BaselineManifest, BaselineStore, PendingBaseline, ProposeOutcome,
    StoredBaseline,
};
pub use diff::{
    compare_files, compare_files_with, compare_images, compare_images_with, load_mask,
    pixelmatch_threshold, DiffConfig, DiffError, DiffOptions, DiffResult, MetricsConfig, Rect,
    SizeMismatchPolicy,
};
pub use regions::ChangedRegion;
