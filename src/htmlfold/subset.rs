//! TrueType glyph subsetting: zero out unused glyph outlines, keep everything
//! else (glyph-id numbering, `cmap`, `hmtx`, `maxp`, `post`, …) untouched.
//!
//! This is a "sparse" subset, not a renumbering one: `numGlyphs` stays
//! exactly what it was, so every table that's indexed or sized by it needs no
//! rewriting at all — only `glyf`/`loca` change. That also means the existing
//! `/CIDToGIDMap /Identity` embedding in `emit.rs` keeps working unmodified;
//! a glyph id in the content stream still means the same glyph it always did,
//! there just isn't outline data behind the ones nobody used. Most of a real
//! font's size lives in glyph outlines (a CJK face's `glyf` table can be
//! megabytes), so this captures the bulk of the win a full renumbering subset
//! would, for a much smaller, lower-risk piece of code.
//!
//! OpenType/CFF fonts (`OTTO` sfnt version — outlines in a `CFF ` table, not
//! `glyf`/`loca`) aren't supported: [`subset`] returns `None` and the caller
//! keeps the original, unsubsetted bytes. Correct either way, just not
//! shrunk for that font.

use std::collections::BTreeSet;

const SFNT_HEADER_LEN: usize = 12;
const TABLE_RECORD_LEN: usize = 16;

struct Sfnt<'a> {
    data: &'a [u8],
    tables: Vec<(String, u32, u32)>, // (tag, offset, length)
}

fn parse_sfnt(data: &[u8]) -> Option<Sfnt<'_>> {
    if data.len() < SFNT_HEADER_LEN {
        return None;
    }
    let version = &data[0..4];
    if version != [0x00, 0x01, 0x00, 0x00] && version != b"true" {
        return None; // not TrueType outlines (e.g. `OTTO` = CFF) — caller falls back
    }
    let num_tables = be_u16(data, 4)? as usize;
    let mut tables = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let rec = SFNT_HEADER_LEN + i * TABLE_RECORD_LEN;
        if rec + TABLE_RECORD_LEN > data.len() {
            return None;
        }
        let tag = std::str::from_utf8(&data[rec..rec + 4]).ok()?.to_string();
        let offset = be_u32(data, rec + 8)?;
        let length = be_u32(data, rec + 12)?;
        tables.push((tag, offset, length));
    }
    Some(Sfnt { data, tables })
}

impl Sfnt<'_> {
    fn table(&self, tag: &str) -> Option<&[u8]> {
        let (_, offset, length) = self.tables.iter().find(|(t, _, _)| t == tag)?;
        self.data
            .get(*offset as usize..(*offset + *length) as usize)
    }
}

fn be_u16(d: &[u8], at: usize) -> Option<u16> {
    d.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}
fn be_i16(d: &[u8], at: usize) -> Option<i16> {
    be_u16(d, at).map(|v| v as i16)
}
fn be_u32(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Component-record byte length for one entry in a composite glyph, and the
/// component glyph id it references — per the TrueType `glyf` composite-glyph
/// layout (OpenType spec, "Composite Glyph Description"). Returns `None` if
/// the record runs past `data`, so a malformed font degrades to "keep
/// everything for this glyph" rather than panicking.
fn composite_component(data: &[u8], at: usize) -> Option<(u16, usize)> {
    let flags = be_u16(data, at)?;
    let glyph_index = be_u16(data, at + 2)?;
    let args_are_words = flags & 0x0001 != 0;
    let has_scale = flags & 0x0008 != 0;
    let has_xy_scale = flags & 0x0040 != 0;
    let has_2x2 = flags & 0x0080 != 0;
    let mut len = 4 + if args_are_words { 4 } else { 2 };
    if has_scale {
        len += 2;
    } else if has_xy_scale {
        len += 4;
    } else if has_2x2 {
        len += 8;
    }
    if at + len > data.len() {
        return None;
    }
    Some((glyph_index, len))
}

/// Every glyph id referenced as a component of the composite glyph at
/// `glyf_bytes` (the SLICE for exactly one glyph, i.e. `glyf[loca[i]..loca[i+1]]`).
/// Empty for a simple glyph (`numberOfContours >= 0`) or an empty/absent one.
fn composite_dependencies(glyf_bytes: &[u8]) -> Vec<u16> {
    if glyf_bytes.len() < 10 {
        return Vec::new();
    }
    let Some(number_of_contours) = be_i16(glyf_bytes, 0) else {
        return Vec::new();
    };
    if number_of_contours >= 0 {
        return Vec::new();
    }
    let mut deps = Vec::new();
    let mut at = 10;
    loop {
        let Some(flags) = be_u16(glyf_bytes, at) else {
            break;
        };
        let Some((gid, rec_len)) = composite_component(glyf_bytes, at) else {
            break;
        };
        deps.push(gid);
        at += rec_len;
        if flags & 0x0020 == 0 {
            break; // MORE_COMPONENTS not set — this was the last one
        }
    }
    deps
}

/// Subsets `font_bytes` down to the glyphs in `used_gids` plus every glyph
/// any of them transitively references as a composite component. `None` if
/// the font isn't TrueType-outline (`glyf`/`loca`/`head`/`maxp` all present)
/// — the caller keeps the whole, unsubsetted font in that case.
pub fn subset(font_bytes: &[u8], used_gids: &BTreeSet<u16>) -> Option<Vec<u8>> {
    let sfnt = parse_sfnt(font_bytes)?;
    let head = sfnt.table("head")?;
    let maxp = sfnt.table("maxp")?;
    let loca = sfnt.table("loca")?;
    let glyf = sfnt.table("glyf")?;

    let index_to_loc_format = be_i16(head, 50)?;
    let num_glyphs = be_u16(maxp, 4)? as usize;

    let glyph_range = |gid: usize| -> Option<(usize, usize)> {
        if index_to_loc_format == 0 {
            let a = be_u16(loca, gid * 2)? as usize * 2;
            let b = be_u16(loca, (gid + 1) * 2)? as usize * 2;
            Some((a, b))
        } else {
            let a = be_u32(loca, gid * 4)? as usize;
            let b = be_u32(loca, (gid + 1) * 4)? as usize;
            Some((a, b))
        }
    };

    // Transitive closure: a kept composite glyph's components must be kept
    // too, or the composite would reference dropped (zero-length) outlines.
    let mut keep: BTreeSet<u16> = used_gids.clone();
    let mut frontier: Vec<u16> = used_gids.iter().copied().collect();
    while let Some(gid) = frontier.pop() {
        let Some((start, end)) = glyph_range(gid as usize) else {
            continue;
        };
        if start >= end || end > glyf.len() {
            continue;
        }
        for dep in composite_dependencies(&glyf[start..end]) {
            if keep.insert(dep) {
                frontier.push(dep);
            }
        }
    }

    // Rebuild glyf (kept glyphs' bytes copied verbatim, dropped glyphs
    // become zero-length) and loca (new offsets into the smaller glyf).
    let mut new_glyf = Vec::with_capacity(glyf.len() / 4); // most fonts: majority of glyphs unused
    let mut new_loca_offsets = Vec::with_capacity(num_glyphs + 1);
    for gid in 0..num_glyphs {
        new_loca_offsets.push(new_glyf.len() as u32);
        if keep.contains(&(gid as u16)) {
            if let Some((start, end)) = glyph_range(gid) {
                if start < end && end <= glyf.len() {
                    new_glyf.extend_from_slice(&glyf[start..end]);
                    if new_glyf.len() % 2 != 0 {
                        new_glyf.push(0); // glyf entries are required to be even-length
                    }
                }
            }
        }
    }
    new_loca_offsets.push(new_glyf.len() as u32);

    let new_loca = if index_to_loc_format == 0 {
        let mut out = Vec::with_capacity(new_loca_offsets.len() * 2);
        for off in &new_loca_offsets {
            out.extend_from_slice(&((off / 2) as u16).to_be_bytes());
        }
        out
    } else {
        let mut out = Vec::with_capacity(new_loca_offsets.len() * 4);
        for off in &new_loca_offsets {
            out.extend_from_slice(&off.to_be_bytes());
        }
        out
    };

    Some(rebuild_sfnt(
        &sfnt,
        &[("glyf", &new_glyf), ("loca", &new_loca)],
    ))
}

/// Reassembles a complete sfnt file: every original table copied verbatim
/// except the ones in `replacements`, table directory offsets/checksums/
/// padding recomputed to match the new layout (tables must start on a 4-byte
/// boundary per the spec, and `head`'s own checksum-adjustment field is
/// excluded from its own checksum — the one real subtlety in this pass).
fn rebuild_sfnt(sfnt: &Sfnt, replacements: &[(&str, &[u8])]) -> Vec<u8> {
    let bytes_for = |tag: &str| -> Vec<u8> {
        replacements
            .iter()
            .find(|(t, _)| *t == tag)
            .map(|(_, b)| b.to_vec())
            .unwrap_or_else(|| sfnt.table(tag).map(|b| b.to_vec()).unwrap_or_default())
    };

    let mut ordered_tags: Vec<&str> = sfnt.tables.iter().map(|(t, _, _)| t.as_str()).collect();
    ordered_tags.sort_unstable(); // sfnt directory is required to be sorted by tag

    let num_tables = ordered_tags.len();
    let header_len = SFNT_HEADER_LEN + num_tables * TABLE_RECORD_LEN;
    let mut body_offset = align4(header_len);
    let mut table_bytes: Vec<(String, Vec<u8>, u32)> = Vec::with_capacity(num_tables); // (tag, bytes, offset)
    for tag in &ordered_tags {
        let bytes = bytes_for(tag);
        let offset = body_offset as u32;
        body_offset = align4(body_offset + bytes.len());
        table_bytes.push((tag.to_string(), bytes, offset));
    }

    let mut out = vec![0u8; body_offset];
    out[0..4].copy_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    out[4..6].copy_from_slice(&(num_tables as u16).to_be_bytes());
    let (search_range, entry_selector, range_shift) = binary_search_params(num_tables as u16);
    out[6..8].copy_from_slice(&search_range.to_be_bytes());
    out[8..10].copy_from_slice(&entry_selector.to_be_bytes());
    out[10..12].copy_from_slice(&range_shift.to_be_bytes());

    for (i, (tag, bytes, offset)) in table_bytes.iter().enumerate() {
        out[*offset as usize..*offset as usize + bytes.len()].copy_from_slice(bytes);
        let checksum = if tag == "head" {
            table_checksum_excluding_adjustment(bytes)
        } else {
            table_checksum(bytes)
        };
        let rec = SFNT_HEADER_LEN + i * TABLE_RECORD_LEN;
        out[rec..rec + 4].copy_from_slice(tag.as_bytes());
        out[rec + 4..rec + 8].copy_from_slice(&checksum.to_be_bytes());
        out[rec + 8..rec + 12].copy_from_slice(&offset.to_be_bytes());
        out[rec + 12..rec + 16].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
    }
    out
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn table_checksum(bytes: &[u8]) -> u32 {
    let mut sum: u32 = 0;
    let mut chunks = bytes.chunks(4);
    for chunk in &mut chunks {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

/// `head`'s own `checkSumAdjustment` field (bytes 8..12) is defined to be
/// excluded when computing `head`'s own table checksum — otherwise the
/// checksum would depend on itself. Zeroed out for the purposes of this sum.
fn table_checksum_excluding_adjustment(head: &[u8]) -> u32 {
    let mut copy = head.to_vec();
    if copy.len() >= 12 {
        copy[8..12].fill(0);
    }
    table_checksum(&copy)
}

fn binary_search_params(num_tables: u16) -> (u16, u16, u16) {
    let mut max_pow2 = 1u16;
    let mut entry_selector = 0u16;
    while max_pow2 * 2 <= num_tables {
        max_pow2 *= 2;
        entry_selector += 1;
    }
    let search_range = max_pow2 * 16;
    let range_shift = num_tables.saturating_mul(16).saturating_sub(search_range);
    (search_range, entry_selector, range_shift)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_test_font() -> Option<Vec<u8>> {
        std::fs::read("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf").ok()
    }

    #[test]
    fn subset_shrinks_a_real_font_and_still_parses() {
        let Some(bytes) = load_test_font() else {
            eprintln!("skipping: test font not present");
            return;
        };
        let font = crate::htmlfold::font::RealFont::load(bytes.clone()).unwrap();
        let mut used = BTreeSet::new();
        for c in "Hello".chars() {
            used.insert(font.glyph_id(c));
        }
        let subsetted = subset(&bytes, &used).expect("TrueType font must subset");
        assert!(
            subsetted.len() < bytes.len(),
            "subset ({}) must be smaller than original ({})",
            subsetted.len(),
            bytes.len()
        );

        // The subset must still be a valid, loadable font.
        let reloaded =
            fontdue::Font::from_bytes(subsetted.as_slice(), fontdue::FontSettings::default())
                .expect("subsetted font must still parse");
        // A kept glyph's metrics must be unchanged.
        let original_metrics =
            fontdue::Font::from_bytes(bytes.as_slice(), fontdue::FontSettings::default())
                .unwrap()
                .metrics('H', 32.0);
        let subset_metrics = reloaded.metrics('H', 32.0);
        assert_eq!(original_metrics.advance_width, subset_metrics.advance_width);
        assert_eq!(original_metrics.width, subset_metrics.width);
        assert_eq!(original_metrics.height, subset_metrics.height);
    }

    #[test]
    fn subset_preserves_composite_glyph_dependencies() {
        // 'é' (e-acute) is commonly a composite glyph (base 'e' + combining
        // acute component) in Latin TrueType fonts. Requesting only 'é'
        // must still keep whatever it depends on, or the accent/base would
        // render as missing outlines.
        let Some(bytes) = load_test_font() else {
            eprintln!("skipping: test font not present");
            return;
        };
        let font = crate::htmlfold::font::RealFont::load(bytes.clone()).unwrap();
        let mut used = BTreeSet::new();
        used.insert(font.glyph_id('é'));
        let subsetted = subset(&bytes, &used).expect("TrueType font must subset");
        let reloaded =
            fontdue::Font::from_bytes(subsetted.as_slice(), fontdue::FontSettings::default())
                .expect("subsetted font must still parse");
        let original =
            fontdue::Font::from_bytes(bytes.as_slice(), fontdue::FontSettings::default()).unwrap();
        let (o, s) = (original.metrics('é', 40.0), reloaded.metrics('é', 40.0));
        assert_eq!(
            o.width, s.width,
            "composite glyph's rendered bounds must be unchanged after subsetting"
        );
        assert_eq!(o.height, s.height);
    }

    #[test]
    fn dropped_glyph_has_empty_outline_in_the_subset() {
        let Some(bytes) = load_test_font() else {
            eprintln!("skipping: test font not present");
            return;
        };
        let font = crate::htmlfold::font::RealFont::load(bytes.clone()).unwrap();
        // Keep only 'A'; some other letter with a real outline should now be dropped.
        let mut used = BTreeSet::new();
        used.insert(font.glyph_id('A'));
        let dropped_gid = font.glyph_id('Z');
        assert_ne!(
            font.glyph_id('A'),
            dropped_gid,
            "test needs two distinct glyphs"
        );
        let subsetted = subset(&bytes, &used).unwrap();
        let sfnt = parse_sfnt(&subsetted).unwrap();
        let head = sfnt.table("head").unwrap();
        let loca = sfnt.table("loca").unwrap();
        let fmt = be_i16(head, 50).unwrap();
        let (start, end) = if fmt == 0 {
            (
                be_u16(loca, dropped_gid as usize * 2).unwrap() as usize * 2,
                be_u16(loca, (dropped_gid as usize + 1) * 2).unwrap() as usize * 2,
            )
        } else {
            (
                be_u32(loca, dropped_gid as usize * 4).unwrap() as usize,
                be_u32(loca, (dropped_gid as usize + 1) * 4).unwrap() as usize,
            )
        };
        assert_eq!(
            start, end,
            "a glyph not in the used set must have zero-length outline data"
        );
    }
}
