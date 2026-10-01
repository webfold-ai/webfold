use super::{convert_bytes, lift, render_streaming, DocFormat, LiftedDoc};
use std::io::Write;

enum Payload {
    Lifted(LiftedDoc),
    Rendered(String),
}

impl Payload {
    fn write<W: Write>(&self, out: &mut W) -> Result<(), String> {
        match self {
            Self::Lifted(doc) => render_streaming(doc, out),
            Self::Rendered(text) => out.write_all(text.as_bytes()).map_err(|e| e.to_string()),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Rendered(text) => text.capacity(),
            Self::Lifted(doc) => {
                let cells = doc
                    .cells
                    .iter()
                    .fold(0usize, |sum, (_, cell)| sum.saturating_add(cell.capacity()));
                let names = doc
                    .section_names
                    .iter()
                    .fold(0usize, |sum, name| sum.saturating_add(name.capacity()));
                cells.saturating_add(names).saturating_add(
                    doc.order
                        .capacity()
                        .saturating_mul(std::mem::size_of::<super::DocCoord>()),
                )
            }
        }
    }
}

struct Entry {
    format: DocFormat,
    source: Vec<u8>,
    payload: Payload,
    bytes: usize,
}

/// A numeric identity selects a slot; a hit additionally requires equal bytes
/// and format. Equality costs O(input bytes), without a collision assumption.
/// Defaults retain at most 128 entries and 32 MiB of source/string/order payload.
/// Hash-table allocation and allocator overhead are not included in this byte
/// account. Oversized documents are converted without retention; filling either
/// limit clears the cache. Conversion and output buffers have separate bounds.
pub struct DocumentCache {
    entries: hashtrinity::Table<u64, Entry>,
    max_entries: usize,
    max_bytes: usize,
    bytes: usize,
    hits: u64,
    misses: u64,
}

impl DocumentCache {
    pub fn new() -> Self {
        Self::with_limits(128, 32 * 1024 * 1024)
    }

    /// Zero in either limit disables retention while preserving conversion.
    pub fn with_limits(max_entries: usize, max_payload_bytes: usize) -> Self {
        Self {
            entries: hashtrinity::Table::new(),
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
        self.entries = hashtrinity::Table::new();
        self.bytes = 0;
    }

    pub fn convert<W: Write>(
        &mut self,
        identity: u64,
        extension: &str,
        data: &[u8],
        out: &mut W,
    ) -> Result<(), String> {
        let format = DocFormat::from_extension(extension)
            .ok_or_else(|| format!("unsupported document extension: {extension}"))?;
        if let Some(entry) = self.entries.get(&identity) {
            if entry.format == format && entry.source == data {
                self.hits = self.hits.saturating_add(1);
                return entry.payload.write(out);
            }
        }
        self.misses = self.misses.saturating_add(1);
        let payload = if format.is_streaming() {
            Payload::Lifted(lift(format, data)?)
        } else {
            Payload::Rendered(convert_bytes(extension, data)?)
        };
        payload.write(out)?;
        let bytes = data.len().saturating_add(payload.bytes());
        if self.max_entries == 0 || bytes > self.max_bytes {
            return Ok(());
        }
        if let Some(old) = self.entries.remove(&identity) {
            self.bytes -= old.bytes;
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
                payload,
                bytes,
            },
        );
        self.bytes += bytes;
        Ok(())
    }
}

impl Default for DocumentCache {
    fn default() -> Self {
        Self::new()
    }
}
