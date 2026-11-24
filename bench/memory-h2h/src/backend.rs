use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::corpus::Doc;

/// What building an index cost. `build_ms` is corpus -> searchable artifact; `boot_ms` is artifact -> ready to
/// answer (opening an mmap, a boot image, a server connection). They are different costs for different systems,
/// so they are never folded together.
#[derive(Clone, Debug, Default)]
pub struct BuildReport {
    pub build_ms: f64,
    pub boot_ms: f64,
    /// Size of everything that must be kept to answer queries (the .mv2, the posting log, the .seed image).
    pub disk_bytes: u64,
    /// Documents the backend actually accepted (a crawler may skip pages).
    pub docs_indexed: usize,
    pub notes: Vec<String>,
}

/// A ranked hit. `path` is optional hierarchical context (tree/PageIndex backends return the section chain).
#[derive(Clone, Debug)]
pub struct Hit {
    pub doc_id: String,
    pub score: f64,
    pub path: Option<Vec<String>>,
}

/// The tenant an index lives in: the product's WORKSPACE key. `personal` stands for the account's own tenant
/// string (the thing every store took before workspaces existed) and `org:<id>` for an organisation.
///
/// Two workspaces never share an index. That is the whole point of carrying a scope through the harness: a system
/// that leaks across workspaces is not a system a multi-user product can put an archive behind, and no quality
/// number says so.
///
/// The table name never contains the key. It is `{base}-t-{suffix}`, where the suffix is the first 16 hex
/// characters of sha256("bench/webfold/index-scope/v1\0" + key) - the same derivation the product uses
/// (webfold-saas-api `src/index.rs::for_tenant`), so a measurement here is a measurement of the shipped naming.
/// CHANGE THE TWO TOGETHER; the unit test in this file pins the expected strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub workspace: String,
}

impl Default for Scope {
    fn default() -> Self {
        Scope::personal("personal")
    }
}

impl Scope {
    /// The personal workspace: `tenant` is the account's own tenant string in the product; in the harness it is a
    /// label that stands for it.
    pub fn personal(tenant: &str) -> Self {
        Scope { workspace: tenant.to_string() }
    }
    /// An organisation workspace.
    pub fn org(id: &str) -> Self {
        Scope { workspace: format!("org:{id}") }
    }
    /// The table name for `base` in this workspace. The key never appears in it.
    pub fn table(&self, base: &str) -> String {
        let mut scoped = b"bench/webfold/index-scope/v1\0".to_vec();
        scoped.extend_from_slice(self.workspace.as_bytes());
        let digest = sha256_hex(&scoped);
        format!("{base}-t-{}", &digest[..16])
    }
    /// The scope bytes, for the record: the key and the table it maps to.
    pub fn describe(&self, base: &str) -> String {
        format!("workspace={} table={}", self.workspace, self.table(base))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut c = match Command::new("sha256sum").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(c) => c,
        Err(_) => return "0".repeat(64),
    };
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(bytes);
    }
    match c.wait_with_output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap_or("").to_string(),
        Err(_) => "0".repeat(64),
    }
}

/// A system under test. `index` and `open` are separate so a backend can be built once and re-opened to time
/// boot latency (and first-query latency) apart from build time.
pub trait Backend {
    fn name(&self) -> String;
    /// The workspace this backend indexes into. A backend that cannot scope its store (the upstream single-tenant
    /// baselines) still reports the scope it was given, and says in `extra_notes` that the scope is RECORDED, NOT
    /// ENFORCED - so a result can never read as a multi-user guarantee it is not.
    fn scope(&self) -> &Scope;
    /// Build from the frozen corpus into `workdir` (an empty directory owned by this run).
    fn index(&mut self, docs: &[Doc], workdir: &PathBuf) -> Result<BuildReport, String>;
    /// Drop in-process state and re-open the artifact built by `index`; returns boot_ms.
    fn open(&mut self, workdir: &PathBuf) -> Result<f64, String>;
    fn query(&mut self, q: &str, k: usize) -> Result<Vec<Hit>, String>;
    /// Raw frame/chunk-level ranking (one Hit per frame, doc id repeated) for systems whose unit is not the document.
    /// None when the backend has no sub-document unit.
    /// Backend-specific counters worth printing next to the metrics (attribution rate, peak RSS, crawl success).
    fn extra_notes(&self) -> Vec<String> {
        vec![]
    }
    fn query_frames(&mut self, _q: &str, _k: usize) -> Option<Result<Vec<Hit>, String>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_name_is_the_products_derivation_and_never_carries_the_key() {
        // Pinned values: the same algorithm as webfold-saas-api src/index.rs::for_tenant
        // (sha256("bench/webfold/index-scope/v1\0" + key), first 16 hex characters).
        assert_eq!(Scope::personal("personal").table("corpus"), "corpus-t-8813b84af1748cfc");
        assert_eq!(Scope::org("7").table("corpus"), "corpus-t-ea49068009c64bbe");
        // The key is not in the name, so a table name leaks no tenant.
        assert!(!Scope::org("7").table("corpus").contains("7"));
    }

    #[test]
    fn two_workspaces_never_share_a_table() {
        assert_ne!(Scope::personal("personal").table("corpus"), Scope::org("7").table("corpus"));
        assert_ne!(Scope::org("7").table("corpus"), Scope::org("8").table("corpus"));
    }
}
