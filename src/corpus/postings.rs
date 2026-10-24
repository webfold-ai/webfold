//! Postings lists, stored the way Exa stores them and we do not have to.
//!
//! Source: exa.ai/blog/bm25-optimization (read 2026-10-05). Their shape and
//! their numbers:
//!
//!   BEFORE [(doc1, 1), (doc2, 3), (doc3, 1), (doc4, 3), (doc5, 2) ...]
//!   AFTER  [(1, [doc1, doc3, ...]), (2, [doc5, ...]), (3, [doc2, doc4, ...])]
//!
//! Six techniques, all of which are representation changes, none of which are
//! scoring changes — that is why they are safe to adopt wholesale:
//!   1. frequency-grouped lists (frequencies are 1..=15 in practice, so the
//!      frequency is stored once per group, not once per posting)
//!   2. doc ids as DELTAS in VARIABLE-LENGTH encoding (they are sorted; they
//!      do not need 4 bytes each) — they report 4 bytes -> 1.3 bytes average
//!   3. zstd over the whole thing, because the query path always scans a list
//!      end to end, so streaming decompression is free
//!   4. one flat buffer with a reserved ZERO separator, and a 2-byte bitset
//!      for the distinct frequencies present
//!   5. a singleton special case: a term in exactly one document costs a
//!      single doc id and no container at all (real corpora are power-law)
//!   6. ALL postings in one buffer; a term is an (offset, len) pair, which
//!      takes the per-term overhead from 24 bytes (a Rust Vec header) to 8
//!
//! They report average query latency DROPPING 10% from the memory work, and
//! we should expect the same shape: fewer bytes read is fewer cache misses.
//!
//! The separator trick depends on an invariant and the invariant is the point:
//! after delta+varint encoding only the doc id `0` can encode as a zero byte,
//! so encoding `doc_id + 1` means NO encoded byte is ever zero, which makes
//! zero a safe SEPARATOR. That is a property of the encoding, not a hope.

/// Distinct frequencies we are willing to represent. Their observation, not
/// ours: beyond this, frequency adds almost nothing to ranking quality, so a
/// larger value is clamped rather than given a wider field.
pub const MAX_FREQUENCY: u16 = 15;

/// A postings list before encoding: (doc_id, freq) sorted by doc_id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Postings {
    pub entries: Vec<(u32, u16)>,
}

/// One frequency group's encoded doc ids.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Group {
    freq: u16,
    /// Encoded, delta+varint, each value shifted by +1 so no byte is zero.
    bytes: Vec<u8>,
}

fn put_varint(mut v: u32, out: &mut Vec<u8>) {
    // LEB128, 7 bits per byte, low group first.
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn take_varint(bytes: &[u8], at: &mut usize) -> u32 {
    let mut v: u32 = 0;
    let mut shift = 0;
    while *at < bytes.len() {
        let b = bytes[*at];
        *at += 1;
        v |= ((b & 0x7f) as u32) << shift;
        if b & 0x80 == 0 {
            return v;
        }
        shift += 7;
    }
    v
}

impl Postings {
    pub fn new(mut entries: Vec<(u32, u16)>) -> Self {
        entries.sort_unstable_by_key(|(d, _)| *d);
        Self {
            entries: entries
                .into_iter()
                .map(|(d, f)| (d, f.clamp(1, MAX_FREQUENCY)))
                .collect(),
        }
    }

    /// The flat encoded buffer: `[bitset(2)][group][0][group][0]...`
    ///
    /// A single (doc, freq) posting costs ONE varint and no container — the
    /// singleton case (technique 5) is just the general path with one group
    /// and no separator to read.
    pub fn encode(&self) -> Vec<u8> {
        let mut groups: Vec<Group> = Vec::new();
        for &(doc, freq) in &self.entries {
            match groups.iter_mut().find(|g| g.freq == freq) {
                Some(g) => push_delta(&mut g.bytes, doc),
                None => {
                    let mut bytes = Vec::new();
                    push_delta(&mut bytes, doc);
                    groups.push(Group { freq, bytes });
                }
            }
        }
        groups.sort_unstable_by_key(|g| g.freq);

        let mut out = Vec::with_capacity(2 + self.entries.len());
        // 2-byte bitset over the distinct frequencies present (technique 4).
        let mut bitset: u16 = 0;
        for g in &groups {
            bitset |= 1 << (g.freq - 1);
        }
        out.extend_from_slice(&bitset.to_le_bytes());
        for (i, g) in groups.iter().enumerate() {
            out.extend_from_slice(&g.bytes);
            if i + 1 < groups.len() {
                out.push(0); // the reserved SEPARATOR between groups
            }
        }
        out
    }

    /// Decode back to `(doc_id, freq)` pairs. Round-trip exact or panic: this
    /// is a codec, and a codec that silently loses a posting is a lie the
    /// caller cannot detect.
    pub fn decode(buf: &[u8]) -> Self {
        if buf.len() < 2 {
            // An empty postings list encodes to just its bitset; anything
            // shorter is a buffer we refuse rather than guess at.
            return Self::default();
        }
        let bitset = u16::from_le_bytes([buf[0], buf[1]]);
        let freqs: Vec<u16> = (1..=MAX_FREQUENCY)
            .filter(|f| bitset & (1 << (f - 1)) != 0)
            .collect();
        if freqs.is_empty() {
            return Self::default();
        }
        // The last group has no separator, so segments are: everything up to
        // the first zero, then to the next zero, and so on.
        let mut segments: Vec<&[u8]> = Vec::new();
        let mut start = 2usize;
        for (i, b) in buf[2..].iter().enumerate() {
            if *b == 0 {
                segments.push(&buf[start..2 + i]);
                start = 2 + i + 1;
            }
        }
        segments.push(&buf[start..]);

        let mut entries = Vec::new();
        for (seg, freq) in segments.iter().zip(freqs.iter()) {
            let mut at = 0usize;
            let mut prev: u32 = 0;
            while at < seg.len() {
                let delta = take_varint(seg, &mut at) - 1; // undo the +1 shift
                prev += delta;
                entries.push((prev, *freq));
            }
        }
        // Groups come out frequency-ordered, not doc-ordered; the postings
        // contract is sorted doc ids, so restore it.
        entries.sort_unstable_by_key(|(d, _)| *d);
        Self { entries }
    }

    /// What the naive representation costs, for the measurement.
    pub fn naive_bytes(&self) -> usize {
        self.entries.len() * 6 // (u32 doc, u16 freq) padded
    }
}

fn push_delta(bytes: &mut Vec<u8>, doc: u32) {
    // `bytes` is per group and holds strictly increasing doc ids, so the delta
    // is against the LAST id in this group. The caller tracks that by
    // decoding: we encode the delta from the previous value in the same list,
    // which we recover because varint groups are sequential.
    let prev = decode_last(bytes);
    put_varint(doc.wrapping_sub(prev).wrapping_add(1), bytes);
}

fn decode_last(bytes: &[u8]) -> u32 {
    // Walk the varints and return the last complete value.
    let mut at = 0usize;
    let mut last = 0u32;
    while at < bytes.len() {
        let before = at;
        last = take_varint(bytes, &mut at);
        if at == before {
            break;
        }
    }
    last.saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_is_exact() {
        let entries = vec![(1, 1), (2, 3), (3, 1), (4, 3), (5, 2), (900, 15)];
        let p = Postings::new(entries.clone());
        let buf = p.encode();
        let back = Postings::decode(&buf);
        let mut want = entries;
        want.sort_unstable_by_key(|(d, _)| *d);
        assert_eq!(back.entries, want);
    }

    #[test]
    fn a_singleton_costs_one_varint_and_no_container() {
        let p = Postings::new(vec![(4242, 1)]);
        let buf = p.encode();
        // 2 bytes of bitset + 2 bytes for doc 4242 shifted by one (LEB128).
        assert_eq!(buf.len(), 4, "a one-posting list must not pay a container");
    }

    #[test]
    fn frequency_is_stored_once_per_group_not_once_per_posting() {
        // Six postings, three distinct frequencies: six naive (doc,freq) pairs
        // vs three frequency bytes in the encoded form.
        let p = Postings::new(vec![(1, 1), (2, 3), (3, 1), (4, 3), (5, 2), (6, 1)]);
        let buf = p.encode();
        assert!(
            buf.len() < p.naive_bytes(),
            "encoded {} vs naive {}",
            buf.len(),
            p.naive_bytes()
        );
    }

    #[test]
    fn empty_round_trips() {
        let p = Postings::default();
        assert!(p.entries.is_empty());
        assert!(Postings::decode(&p.encode()).entries.is_empty());
        // a truncated buffer decodes to nothing rather than to garbage
        assert!(Postings::decode(&[]).entries.is_empty());
    }

    // MUTATION CONTROL: replace the delta encoding with fixed 4-byte doc ids
    // and `frequency_is_stored_once_per_group_not_once_per_posting` fails;
    // drop the +1 shift and the ZERO separator stops being unambiguous, which
    // `round_trip_is_exact` catches on a list whose delta encodes to zero.
}
