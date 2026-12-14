// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Import cookies from a local Chrome or Firefox profile.
//!
//! Reads the browser's SQLite cookie store through a copy, so the live database is never opened
//! in place and a running browser is not disturbed. Returns plain cookie records.
//!
//! Scope of this port: cookies only. Chrome encrypted values decrypt in three ways:
//! - AES-128-CBC `v10`/`v11` with the Linux (`peanuts`, Secret Service via `secret-tool`) or macOS
//!   (Keychain via `security`) password, through [`import_chrome_cookies_for_platform`];
//! - AES-256-GCM `v10`/`v11`/`v20` with a caller-supplied raw key, through
//!   [`import_chrome_cookies`].
//!
//! Windows DPAPI over `Local State` and the v20 app-bound key are not acquired; they return errors.
//! Local storage and IndexedDB are not ported.

#![cfg(feature = "cookie-import")]

mod chrome;
mod crypto;
mod firefox;
mod keyring;

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context, Result};
use iotadb::sqlite::{record_columns, Db, Value};

pub use chrome::{
    import_chrome_cookies, import_chrome_cookies_for_platform, import_chrome_cookies_with,
    CbcPlatform, ChromeKeyMaterial,
};
pub use firefox::import_firefox_cookies;
pub use keyring::{ChromiumBrowser, KeyringPassword, MacKeychain, SecretTool};

/// One imported cookie. Field names and meanings match `cdp::cookies::Cookie` (the webfold jar's
/// record). That type is `pub(super)` inside `cdp`, so it cannot be named from here; convert
/// field-for-field when feeding a jar.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedCookie {
    pub name: String,
    pub value: String,
    /// Lower-case host. A leading dot marks a domain cookie (`.example.com`).
    pub domain: String,
    pub path: String,
    /// Seconds since the Unix epoch; `-1.0` for a session cookie.
    pub expires: f64,
    pub http_only: bool,
    pub secure: bool,
    /// `"Strict"`, `"Lax"` or `"None"`; `None` when the browser recorded no value.
    pub same_site: Option<String>,
}

/// Firefox and Chrome both store SameSite as 0 none, 1 lax, 2 strict. Anything else (Chrome's -1
/// "unspecified") maps to `None`.
fn same_site_name(code: i64) -> Option<String> {
    match code {
        0 => Some("None".into()),
        1 => Some("Lax".into()),
        2 => Some("Strict".into()),
        _ => None,
    }
}

/// A temporary directory removed on drop.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "webfold-cookie-import-{label}-{}-{}",
            process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)
            .with_context(|| format!("failed to create scratch directory `{}`", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A read-only copy of a SQLite database plus its WAL. The copy is taken so that WAL content
/// not yet checkpointed is still visible, and the browser's file is never written. This is not
/// an online-backup transaction: the source should be quiet while it is copied.
pub(super) struct SqliteSnapshot {
    db: Db,
    _dir: ScratchDir,
}

impl SqliteSnapshot {
    pub(super) fn open(source: &Path, label: &str) -> Result<Self> {
        let dir = ScratchDir::new("snapshot")?;
        let database = dir.0.join("database.sqlite");
        fs::copy(source, &database)
            .with_context(|| format!("failed to snapshot {label} `{}`", source.display()))?;
        // `-shm` is deliberately not copied: iotadb reads the main file and the committed WAL
        // frames directly, so the shared-memory index has nothing to add.
        let companion = companion_path(source, "-wal");
        match fs::copy(&companion, dir.0.join("database.sqlite-wal")) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("failed to snapshot {label} `{}`", companion.display())
                });
            }
        }
        let db = Db::open(&database).with_context(|| format!("failed to open {label} snapshot"))?;
        Ok(Self { db, _dir: dir })
    }

    /// Every row of `table`, addressed by the column names in its `CREATE TABLE` statement.
    pub(super) fn rows(&self, table: &str) -> Result<Vec<Row>> {
        let columns = self.column_names(table)?;
        let mut rows = Vec::new();
        let seen = self.db.scan_table(table, &mut |payload| {
            let values = record_columns(payload)
                .into_iter()
                .map(Cell::from)
                .collect();
            rows.push(Row {
                columns: columns.clone(),
                values,
            });
        });
        seen.ok_or_else(|| anyhow::anyhow!("cookie store has no `{table}` table"))?;
        Ok(rows)
    }

    /// The declared column names of `table`, read from `sqlite_master`.
    fn column_names(&self, table: &str) -> Result<Vec<String>> {
        let mut sql = None;
        self.db.scan_root(1, &mut |payload| {
            let cols = record_columns(payload);
            if cols.len() >= 5 {
                if let (Some(kind), Some(name), Some(statement)) =
                    (cols[0].as_text(), cols[1].as_text(), cols[4].as_text())
                {
                    if kind == "table" && name.eq_ignore_ascii_case(table) {
                        sql = Some(statement.to_owned());
                    }
                }
            }
        });
        let sql = sql.ok_or_else(|| anyhow::anyhow!("cookie store has no `{table}` table"))?;
        parse_create_table_columns(&sql)
            .ok_or_else(|| anyhow::anyhow!("`{table}` has an unreadable CREATE TABLE statement"))
    }
}

/// One decoded SQLite value, owned so it outlives the page it was read from.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Blob(Vec<u8>),
    Text(Vec<u8>),
}

impl From<Value<'_>> for Cell {
    fn from(value: Value<'_>) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Int(number) => Self::Int(number),
            Value::Real(number) => Self::Real(number),
            Value::Blob(bytes) => Self::Blob(bytes.to_vec()),
            Value::Text(bytes) => Self::Text(bytes.to_vec()),
        }
    }
}

/// One row of a cookie table, addressed by column name (SQLite names are case-insensitive).
pub(super) struct Row {
    columns: Vec<String>,
    values: Vec<Cell>,
}

impl Row {
    fn cell(&self, name: &str) -> Result<&Cell> {
        let index = self
            .columns
            .iter()
            .position(|column| column.eq_ignore_ascii_case(name))
            .ok_or_else(|| anyhow::anyhow!("cookie store has no `{name}` column"))?;
        Ok(self.values.get(index).unwrap_or(&Cell::Null))
    }

    pub(super) fn text(&self, name: &str) -> Result<String> {
        match self.cell(name)? {
            Cell::Text(bytes) => {
                String::from_utf8(bytes.clone()).with_context(|| format!("`{name}` is not UTF-8"))
            }
            other => anyhow::bail!("`{name}` is not text: {other:?}"),
        }
    }

    /// Text or an integer rendered as text (the `meta.version` value is either).
    pub(super) fn text_or_int(&self, name: &str) -> Result<String> {
        match self.cell(name)? {
            Cell::Text(bytes) => {
                String::from_utf8(bytes.clone()).with_context(|| format!("`{name}` is not UTF-8"))
            }
            Cell::Int(number) => Ok(number.to_string()),
            other => anyhow::bail!("`{name}` is not text or an integer: {other:?}"),
        }
    }

    pub(super) fn int(&self, name: &str) -> Result<i64> {
        match self.cell(name)? {
            Cell::Int(number) => Ok(*number),
            other => anyhow::bail!("`{name}` is not an integer: {other:?}"),
        }
    }

    pub(super) fn blob(&self, name: &str) -> Result<Vec<u8>> {
        match self.cell(name)? {
            Cell::Blob(bytes) => Ok(bytes.clone()),
            Cell::Text(bytes) => Ok(bytes.clone()),
            Cell::Null => Ok(Vec::new()),
            other => anyhow::bail!("`{name}` is not a blob: {other:?}"),
        }
    }
}

/// Column names of a `CREATE TABLE` statement, skipping table constraints.
fn parse_create_table_columns(sql: &str) -> Option<Vec<String>> {
    let open = sql.find('(')?;
    let bytes = sql.as_bytes();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut end = None;
    for (index, &byte) in bytes.iter().enumerate().skip(open) {
        if let Some(close) = quote {
            if byte == close {
                quote = None;
            }
            continue;
        }
        match byte {
            b'\'' | b'"' | b'`' => quote = Some(byte),
            b'[' => quote = Some(b']'),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(index);
                    break;
                }
            }
            _ => {}
        }
    }
    let mut columns = Vec::new();
    for part in split_top_level(&sql[open + 1..end?]) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let head = part.to_ascii_uppercase();
        if ["PRIMARY", "UNIQUE", "CHECK", "FOREIGN", "CONSTRAINT"]
            .iter()
            .any(|keyword| head.starts_with(keyword))
        {
            continue;
        }
        columns.push(first_identifier(part)?);
    }
    Some(columns)
}

/// Split on commas that are not inside parentheses or quotes.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut start = 0usize;
    for (index, character) in text.char_indices() {
        if let Some(close) = quote {
            if character == close {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' | '`' => quote = Some(character),
            '[' => quote = Some(']'),
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

/// The first token of a column definition: a bare identifier or a quoted one.
fn first_identifier(definition: &str) -> Option<String> {
    let definition = definition.trim_start();
    let first = definition.chars().next()?;
    match first {
        '"' | '`' | '\'' => {
            let rest = &definition[first.len_utf8()..];
            let end = rest.find(first)?;
            Some(rest[..end].to_owned())
        }
        '[' => {
            let end = definition.find(']')?;
            Some(definition[1..end].to_owned())
        }
        _ => {
            let end = definition
                .find(|character: char| !(character.is_alphanumeric() || character == '_'))
                .unwrap_or(definition.len());
            Some(definition[..end].to_owned())
        }
    }
}

fn companion_path(source: &Path, suffix: &str) -> PathBuf {
    let mut companion = source.as_os_str().to_owned();
    companion.push(suffix);
    companion.into()
}

#[cfg(test)]
mod tests;
