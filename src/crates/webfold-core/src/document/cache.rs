use std::io::Write;

struct Entry {
    format: &'static str,
    source: Vec<u8>,
    rendered: String,
    bytes: usize,
}

/// A numeric identity selects a slot; a hit also requires equal source bytes and format.
/// Defaults retain at most 128 entries and 32 MiB of source plus rendered-string capacity.
/// Hash-table allocation and allocator overhead are excluded from this payload account.
/// Oversized documents are converted without retention; reaching either bound clears the cache.
/// Cached conversions retain rendered Markdown; direct `convert_streaming` calls remain the
/// write-through path for delegated formats.
pub struct DocumentCache {
    entries: apeiron::map::hashtrinity::Table<u64, Entry>,
    max_entries: usize,
    max_bytes: usize,
    bytes: usize,
    hits: u64,
    misses: u64,
}

fn format_key(extension: &str) -> Option<&'static str> {
    match extension.to_ascii_lowercase().as_str() {
        "xlsx" | "xlsm" => Some("xlsx"),
        "xlsb" => Some("xlsb"),
        "xls" => Some("xls"),
        "ods" => Some("ods"),
        "docx" => Some("docx"),
        "docm" => Some("docm"),
        "pptx" => Some("pptx"),
        "odt" => Some("odt"),
        "odp" => Some("odp"),
        "epub" => Some("epub"),
        "rtf" => Some("rtf"),
        "csv" => Some("csv"),
        _ => None,
    }
}

impl DocumentCache {
    pub fn new() -> Self {
        Self::with_limits(128, 32 * 1024 * 1024)
    }

    /// Zero in either limit disables retention while preserving conversion.
    pub fn with_limits(max_entries: usize, max_payload_bytes: usize) -> Self {
        Self {
            entries: apeiron::map::hashtrinity::Table::new(),
            max_entries,
            max_bytes: max_payload_bytes,
            bytes: 0,
            hits: 0,
            misses: 0,
        }
    }

    pub fn hits(&self) -> u64 {
        self.hits
    }

    pub fn misses(&self) -> u64 {
        self.misses
    }

    pub fn retained_entries(&self) -> usize {
        self.entries.len()
    }

    pub fn retained_payload_bytes(&self) -> usize {
        self.bytes
    }

    pub fn clear(&mut self) {
        self.entries = apeiron::map::hashtrinity::Table::new();
        self.bytes = 0;
    }

    pub fn convert<W: Write>(
        &mut self,
        identity: u64,
        extension: &str,
        data: &[u8],
        out: &mut W,
    ) -> Result<(), String> {
        let format = format_key(extension)
            .ok_or_else(|| format!("unsupported document extension: {extension}"))?;
        if let Some(entry) = self.entries.get(&identity) {
            if entry.format == format && entry.source == data {
                self.hits = self.hits.saturating_add(1);
                return out
                    .write_all(entry.rendered.as_bytes())
                    .map_err(|e| e.to_string());
            }
        }

        self.misses = self.misses.saturating_add(1);
        let rendered = super::convert_bytes(extension, data)?;
        out.write_all(rendered.as_bytes())
            .map_err(|e| e.to_string())?;
        let bytes = data.len().saturating_add(rendered.capacity());
        if self.max_entries == 0 || bytes > self.max_bytes {
            return Ok(());
        }
        if let Some(old) = self.entries.remove(&identity) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        if self.entries.len() >= self.max_entries
            || self
                .bytes
                .checked_add(bytes)
                .is_none_or(|total| total > self.max_bytes)
        {
            self.clear();
        }
        self.entries.put(
            identity,
            Entry {
                format,
                source: data.to_vec(),
                rendered,
                bytes,
            },
        );
        self.bytes = self.bytes.saturating_add(bytes);
        Ok(())
    }
}

impl Default for DocumentCache {
    fn default() -> Self {
        Self::new()
    }
}
