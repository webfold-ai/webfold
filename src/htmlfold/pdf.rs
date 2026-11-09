//! PDF object graph and writer.
//!
//! The object table itself is a fold: `Table<u32, Object>` keyed by PDF object
//! number, mirroring pdffold's own "the xref IS the hashmap" invariant but for
//! the write direction — `Document::add` is `Table::put`, O(1), no scan. Byte
//! offsets for the real xref table are recorded as objects are serialized into
//! a growing `Vec<u8>` (each object's offset is simply "current buffer length"
//! at the moment it's written), so nothing needs a second pass to know where
//! anything landed.

use apeiron::map::hashtrinity::Table;

#[derive(Clone, Debug)]
pub enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// A PDF literal string, e.g. text shown with `Tj`. Escaped on write.
    Str(String),
    Name(String),
    Array(Vec<Object>),
    Dict(Vec<(String, Object)>),
    /// Indirect reference: `N 0 R`.
    Ref(u32),
    /// A stream object: its dict plus raw (already-encoded) bytes.
    Stream(Vec<(String, Object)>, Vec<u8>),
}

impl Object {
    pub fn dict(pairs: impl IntoIterator<Item = (&'static str, Object)>) -> Object {
        Object::Dict(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Object::Null => out.extend_from_slice(b"null"),
            Object::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
            Object::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
            Object::Real(n) => out.extend_from_slice(format!("{n:.4}").as_bytes()),
            Object::Str(s) => {
                out.push(b'(');
                for &b in s.as_bytes() {
                    if b == b'(' || b == b')' || b == b'\\' {
                        out.push(b'\\');
                    }
                    out.push(b);
                }
                out.push(b')');
            }
            Object::Name(n) => {
                out.push(b'/');
                out.extend_from_slice(n.as_bytes());
            }
            Object::Array(items) => {
                out.push(b'[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(b' ');
                    }
                    item.write(out);
                }
                out.push(b']');
            }
            Object::Dict(pairs) => write_dict(pairs, out),
            Object::Ref(n) => {
                out.extend_from_slice(format!("{n} 0 R").as_bytes());
            }
            Object::Stream(pairs, bytes) => {
                // `/Length` is always computed here, from the real byte
                // count, never trusted from the caller — a hand-maintained
                // Length is exactly the kind of thing that silently drifts
                // out of sync (found live: `/FontFile2`'s stream was missing
                // it entirely, which corrupted the whole PDF's parsing).
                // Any caller-supplied "Length" is dropped rather than
                // duplicated in the dict.
                let mut with_length: Vec<(String, Object)> = pairs
                    .iter()
                    .filter(|(k, _)| k != "Length")
                    .cloned()
                    .collect();
                with_length.push(("Length".to_string(), Object::Int(bytes.len() as i64)));
                write_dict(&with_length, out);
                out.extend_from_slice(b"\nstream\n");
                out.extend_from_slice(bytes);
                out.extend_from_slice(b"\nendstream");
            }
        }
    }
}

fn write_dict(pairs: &[(String, Object)], out: &mut Vec<u8>) {
    out.extend_from_slice(b"<< ");
    for (key, value) in pairs {
        out.push(b'/');
        out.extend_from_slice(key.as_bytes());
        out.push(b' ');
        value.write(out);
        out.push(b' ');
    }
    out.extend_from_slice(b">>");
}

/// The object graph, folded: object number → object. `next_id` hands out
/// fresh numbers in order, so callers never juggle numbering by hand — reserve
/// with [`Document::reserve`], fill in with [`Document::set`].
#[derive(Default)]
pub struct Document {
    objects: Table<u32, Object>,
    next_id: u32,
}

impl Document {
    pub fn new() -> Self {
        // Object 0 is reserved by the PDF spec for the free-list head.
        Document {
            objects: Table::new(),
            next_id: 1,
        }
    }

    /// Add an object, returning its freshly assigned number.
    pub fn add(&mut self, obj: Object) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.put(id, obj);
        id
    }

    /// Reserve a number now, fill in the object later (for forward references
    /// — e.g. a page needs its content-stream's id before that stream exists).
    pub fn reserve(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn set(&mut self, id: u32, obj: Object) {
        self.objects.put(id, obj);
    }

    /// Serialize header, every object (offsets recorded as they're written),
    /// xref table, and trailer. `root` is the `/Catalog` object's number.
    pub fn write(&self, root: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

        let mut offsets: apeiron::map::hashtrinity::CoordMap<u32, usize> =
            Table::coordinate_with_capacity(self.next_id as usize);
        let mut ids: Vec<u32> = (1..self.next_id).collect();
        ids.sort_unstable();
        for id in ids {
            let Some(obj) = self.objects.get(&id) else {
                continue;
            };
            offsets.put(id, out.len());
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            obj.write(&mut out);
            out.extend_from_slice(b"\nendobj\n");
        }

        let xref_offset = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", self.next_id).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for id in 1..self.next_id {
            match offsets.get(&id) {
                Some(&offset) => {
                    out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
                }
                None => out.extend_from_slice(b"0000000000 65535 f \n"),
            }
        }

        out.extend_from_slice(b"trailer\n");
        Object::dict([
            ("Size", Object::Int(self.next_id as i64)),
            ("Root", Object::Ref(root)),
        ])
        .write(&mut out);
        out.extend_from_slice(format!("\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Found live: `/FontFile2`'s stream had `/Length1` (a real, distinct
    /// key) but no `/Length` at all, since the caller only ever added
    /// `Length1` and the writer trusted whatever the caller supplied (or
    /// didn't). A reader had no way to know where a 500KB binary stream
    /// ended, corrupting the whole PDF's parsing. `/Length` must always be
    /// present and correct regardless of what the caller passes.
    #[test]
    fn stream_length_is_always_present_and_correct_even_with_other_keys() {
        let mut doc = Document::new();
        let bytes = vec![0u8; 12345];
        let id = doc.add(Object::Stream(
            vec![("Length1".into(), Object::Int(999))],
            bytes,
        ));
        doc.set(
            id + 1,
            Object::dict([
                ("Type", Object::Name("Catalog".into())),
                ("Pages", Object::Ref(id)),
            ]),
        );
        let out = doc.write(id + 1);
        let text = String::from_utf8_lossy(&out);
        assert!(
            text.contains("/Length1 999"),
            "a distinct, real key must survive untouched"
        );
        assert!(
            text.contains("/Length 12345"),
            "the writer's own byte count must be present"
        );
        assert!(
            !text.contains("/Length 0") && text.matches("/Length ").count() == 1,
            "exactly one /Length, and it must not be a stale/caller-supplied value"
        );
    }

    /// A minimal but complete, spec-valid single-page PDF: catalog → pages
    /// tree → one page → one content stream painting nothing (empty stream is
    /// legal). Verifies the object graph + xref + trailer plumbing in
    /// isolation, before any HTML/CSS/layout exists to drive it.
    #[test]
    fn writes_a_structurally_valid_empty_page() {
        let mut doc = Document::new();
        let pages_id = doc.reserve();
        let page_id = doc.reserve();
        let content_id = doc.add(Object::Stream(Vec::new(), Vec::new()));
        doc.set(
            page_id,
            Object::dict([
                ("Type", Object::Name("Page".into())),
                ("Parent", Object::Ref(pages_id)),
                (
                    "MediaBox",
                    Object::Array(vec![
                        Object::Int(0),
                        Object::Int(0),
                        Object::Int(612),
                        Object::Int(792),
                    ]),
                ),
                ("Contents", Object::Ref(content_id)),
            ]),
        );
        doc.set(
            pages_id,
            Object::dict([
                ("Type", Object::Name("Pages".into())),
                ("Kids", Object::Array(vec![Object::Ref(page_id)])),
                ("Count", Object::Int(1)),
            ]),
        );
        let catalog_id = doc.add(Object::dict([
            ("Type", Object::Name("Catalog".into())),
            ("Pages", Object::Ref(pages_id)),
        ]));

        let bytes = doc.write(catalog_id);
        let text = String::from_utf8_lossy(&bytes);

        assert!(text.starts_with("%PDF-1.7\n"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Type /Catalog"));
        assert!(text.contains("/Type /Pages"));
        assert!(text.contains("/Type /Page"));
        assert!(text.contains("startxref"));

        // Every object's recorded xref offset must actually point at that
        // object's "N 0 obj" line — the one invariant that makes a PDF
        // openable at all. Work against the raw byte buffer, not the
        // (possibly lossy) UTF-8 string: xref lines themselves are always
        // pure ASCII, so parsing them from `text` is fine, but re-indexing
        // into `text` afterward would be wrong if a lossy replacement ever
        // shifted byte positions upstream of the offset being checked.
        for line in text.lines() {
            let Some(rest) = line.strip_suffix(" n ") else {
                continue;
            };
            let Some(offset_str) = rest.split_whitespace().next() else {
                continue;
            };
            let Ok(offset) = offset_str.parse::<usize>() else {
                continue;
            };
            let at_offset = std::str::from_utf8(&bytes[offset..offset + 20]).unwrap();
            let object_number_ends = at_offset.find(' ').unwrap();
            assert!(
                at_offset[..object_number_ends].parse::<u32>().is_ok()
                    && at_offset[object_number_ends..].contains("obj"),
                "offset {offset} doesn't land on an 'N 0 obj' header, found: {at_offset:?}"
            );
        }
    }
}
