#![allow(dead_code)]

// This is an extraction harness, not an independent model. Charon follows the
// path attributes and translates the actual runtime definitions in core.rs,
// coordinator.rs, frames.rs and readiness.rs.
//
// Include boundary. `coordinator.rs` names three crate-root modules:
// `crate::acquisition::frames`, `crate::acquisition::readiness` and
// `crate::html_extract`. The two acquisition modules are included below as
// production files; neither reaches any other crate module
// (`frames.rs` uses only `std::collections`, `readiness.rs` names no external
// path), so the acquisition boundary closes at them.
//
// `crate::html_extract` is NOT included. Its three items (`AriaHiddenPolicy`,
// `FormContentPolicy`, `ExtractionOptions`) are defined in
// `src/html_extract.rs`, and that file cannot be hosted from a proof harness.
// Measured on this lane with the same Charon invocation:
//
//   * a `#[path]` include of `src/html_extract.rs` resolves its own
//     `mod content;`, `mod extraction_state;`, `mod script_authority;` and
//     `mod table;` against the include's parent directory `src/`, which holds
//     no such files (4 x `error[E0583]`);
//   * `mod scan;` resolves to `src/scan.rs` — the crawler scanner, not
//     `src/html_extract/scan.rs` — so the include silently substitutes a
//     different module (`error[E0432]` on `scan::{find_ci, has_attr_name,
//     is_void_tag, rawtext_end, tag_end}`);
//   * writing the path as `../src/html_extract/./html_extract.rs` so the real
//     submodules resolve is rejected before parsing:
//     `couldn't find file .../src/html_extract/./html_extract.rs`;
//   * adding `src/css.rs`, `src/dom.rs` and `src/headless.rs` still fails: the
//     real `content.rs` calls `crate::css::{state_shows, state_toggle_hidden}`
//     (2 unconditional sites), and that closure needs `crate::stealth`,
//     `crate::transport`, `tokio`, `env!("CARGO_PKG_VERSION")` and the
//     `hashtrinity` extern behind `Template`/`ChunkSeed` — 38 errors, exit 2.
//
// The policy types below are therefore a declared stand-in for a file the
// harness cannot host, not a model: they are verbatim the production
// definitions, `regen_acquisition.sh` fails if they drift from
// `src/html_extract.rs` or if the admitted `--start-from` surface changes, and
// the three extracted functions (`core::action_eligible`,
// `core::reserve_action`, `coordinator::select_strategy`) do not mention them.
// Nothing over these types is proved while this stand-in is the only source of
// them.

// Verbatim from `src/html_extract.rs`; the drift check above is what keeps the
// two copies one artifact.
mod html_extract {
    /// Controls extraction of ordinary text beneath `aria-hidden="true"` ancestors.
    /// This policy does not evaluate computed CSS or guarantee visual visibility.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub enum AriaHiddenPolicy {
        /// Preserve the default behavior and omit the marked subtree.
        #[default]
        ExcludeSubtree,
        /// Include text from the marked subtree, subject to every other extraction guard.
        IncludeSubtree,
    }

    /// Controls literal text extraction beneath ordinary form elements.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub enum FormContentPolicy {
        /// Preserve default form exclusion and the existing ASP.NET form exception.
        #[default]
        ExcludeOrdinaryFormText,
        /// Include ordinary form text while keeping controls and payloads excluded.
        IncludeNonControlText,
    }

    /// Options for HTML-to-Markdown extraction.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct ExtractionOptions {
        /// Handling for content marked `aria-hidden="true"`.
        pub aria_hidden: AriaHiddenPolicy,
        /// Handling for literal text within ordinary form elements.
        pub form_content: FormContentPolicy,
    }
}

#[path = "../src/crates/webfold-core/src/acquisition/core.rs"]
mod core;
#[path = "../src/crates/webfold-core/src/acquisition/coordinator.rs"]
mod coordinator;
#[path = "../src/crates/webfold-core/src/acquisition/frames.rs"]
mod frames;
#[path = "../src/crates/webfold-core/src/acquisition/readiness.rs"]
mod readiness;

// The production path the acquisition sources import. Declared as re-exports so
// the extracted items keep their defining module names (`core::`, `coordinator::`)
// in the generated model; a nested `mod acquisition { mod core; }` would rename
// them and change `proof/AcquisitionMath.lean`.
mod acquisition {
    #[allow(unused_imports)]
    pub(crate) use super::{coordinator, core, frames, readiness};
}

pub use core::{action_eligible, reserve_action};
pub use coordinator::{select_strategy, ResponseKind, RuntimeCapability, Strategy};
// The scalar frame-edge bound decision. Its inputs are two words and two flags
// and it returns one enum, so it translates into the same scalar carrier as the
// kernels above with no `String`, `Vec`, map, set, slice or loop in the admitted
// body. `proof/regen_extraction_state.sh` admits this root and pins its generated
// body; `regen_acquisition.sh` does not admit it and its admitted surface is
// unchanged by it.
pub use frames::{decide_edge_bounds, EdgeBound};