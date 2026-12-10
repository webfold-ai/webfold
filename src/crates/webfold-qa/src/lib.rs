//! `webfold-qa` — visual regression and QA on webfold's own renderer.
//!
//! Renders a page with webfold (in-process) or over CDP, diffs it against a
//! content-addressed baseline, and emits HTML, JUnit XML, JSON and a hashed
//! evidence manifest. Also here: the HTML accessibility audit that reads the
//! same resolved markup, a feature-flag evaluator and an API mock replayer.
//!
//! Parity with Argos, Lost Pixel, Hercules, Keploy and Unleash is partial by
//! design; `CLAIMS.md` at the repository root states exactly which claim is
//! `tested`, `measured`, `asserted` or `unchecked`, and with which harness.
//!
//! Ported from `webfold-ai/webfold-qa` (2026-11-19), which is archived.

pub mod agent;
pub mod axis;
pub mod capture;
pub mod evidence;
pub mod flags;
pub mod fsutil;
pub mod gateway;
pub mod replay;
pub mod report;
pub mod spbench_bridge;
pub mod visual;

pub use agent::invariant::{
    audit_html, contrast_ratio, relative_luminance, AuditReport, InvariantViolation,
};
pub use agent::rendered::{
    audit_aria, audit_contrast, audit_focus_obscured, audit_keyboard_focus, audit_language,
    audit_rendered, audit_target_size, parse_html, GlossaContext,
};
pub use evidence::cert::{ReleaseCertificate, TestCase, TestSuite};
pub use flags::eval::{FeatureFlag, FlagContext, FlagRegistry, FlagStrategy};
pub use gateway::proxy::{ChatCompletionRequest, ChatCompletionResponse, ChatMessage, LlmGateway};
pub use image;
pub use replay::mock::{MockInteraction, MockSession};
pub use spbench_bridge::{BenchmarkEntry, SpbenchReport};
pub use visual::diff::{
    compare_files, compare_files_with, compare_images, compare_images_with, DiffConfig, DiffError,
    DiffOptions, DiffResult, MetricsConfig, Rect, SizeMismatchPolicy,
};
pub use visual::regions::ChangedRegion;
