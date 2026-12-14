// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Firefox `cookies.sqlite` (`moz_cookies`) reader. Firefox stores cookies unencrypted.

use std::path::Path;

use anyhow::Result;

use super::{same_site_name, ImportedCookie, SqliteSnapshot};

/// Read `<profile>/cookies.sqlite`. A profile without that file yields no cookies.
pub fn import_firefox_cookies(profile: &Path) -> Result<Vec<ImportedCookie>> {
    let source = profile.join("cookies.sqlite");
    if !source.is_file() {
        return Ok(Vec::new());
    }
    let snapshot = SqliteSnapshot::open(&source, "Firefox cookies")?;
    let mut cookies = Vec::new();
    for row in snapshot.rows("moz_cookies")? {
        // Container, private-browsing and partitioned cookies carry origin attributes. Flattening
        // them into the default jar would change their isolation, so they are skipped.
        if !row.text("originAttributes")?.is_empty() {
            continue;
        }
        let expiry = row.int("expiry")?;
        cookies.push(ImportedCookie {
            name: row.text("name")?,
            value: row.text("value")?,
            path: row.text("path")?,
            expires: if expiry <= 0 { -1.0 } else { expiry as f64 },
            http_only: row.int("isHttpOnly")? != 0,
            secure: row.int("isSecure")? != 0,
            same_site: same_site_name(row.int("sameSite")?),
            domain: row.text("host")?.to_ascii_lowercase(),
        });
    }
    Ok(cookies)
}
