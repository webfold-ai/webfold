// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Firefox `cookies.sqlite` (`moz_cookies`) reader. Firefox stores cookies unencrypted.

use std::path::Path;

use anyhow::{Context, Result};

use super::{same_site_name, ImportedCookie, SqliteSnapshot};

/// Read `<profile>/cookies.sqlite`. A profile without that file yields no cookies.
pub fn import_firefox_cookies(profile: &Path) -> Result<Vec<ImportedCookie>> {
    let source = profile.join("cookies.sqlite");
    if !source.is_file() {
        return Ok(Vec::new());
    }
    let snapshot = SqliteSnapshot::open(&source, "Firefox cookies")?;
    let mut statement = snapshot
        .connection()
        .prepare(
            "SELECT name,value,host,path,expiry,isSecure,isHttpOnly,sameSite,originAttributes \
             FROM moz_cookies",
        )
        .context("Firefox cookies database has an unsupported schema")?;
    let rows = statement.query_map([], |row| {
        Ok(FirefoxCookieRow {
            name: row.get(0)?,
            value: row.get(1)?,
            host: row.get(2)?,
            path: row.get(3)?,
            expiry: row.get(4)?,
            secure: row.get::<_, i64>(5)? != 0,
            http_only: row.get::<_, i64>(6)? != 0,
            same_site: row.get(7)?,
            origin_attributes: row.get(8)?,
        })
    })?;
    let mut cookies = Vec::new();
    for row in rows {
        let row = row?;
        // Container, private-browsing and partitioned cookies carry origin attributes. Flattening
        // them into the default jar would change their isolation, so they are skipped.
        if !row.origin_attributes.is_empty() {
            continue;
        }
        cookies.push(ImportedCookie {
            name: row.name,
            value: row.value,
            path: row.path,
            expires: if row.expiry <= 0 {
                -1.0
            } else {
                row.expiry as f64
            },
            http_only: row.http_only,
            secure: row.secure,
            same_site: same_site_name(row.same_site),
            domain: row.host.to_ascii_lowercase(),
        });
    }
    Ok(cookies)
}

struct FirefoxCookieRow {
    name: String,
    value: String,
    host: String,
    path: String,
    expiry: i64,
    secure: bool,
    http_only: bool,
    same_site: i64,
    origin_attributes: String,
}
