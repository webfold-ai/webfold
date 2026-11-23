//! Image sniffing from the bytes of a response: format by magic number, natural size from the
//! decoder when it supports the format or else from the file header, and animation flags.
//! Plain byte parsing; nothing here trusts a length it has not bounds-checked.

use crate::render::images::decode;

/// Bodies larger than this are not decoded; their size comes from the header only.
pub const DECODE_CAP: usize = 4 * 1024 * 1024;

/// What the bytes of one image say about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    pub format: &'static str,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub animated: Option<bool>,
}

/// The format named by the leading bytes, or `None` for anything else.
pub fn format_of(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some("png");
    }
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpeg");
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        return Some("gif");
    }
    if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        return Some("webp");
    }
    if b.len() >= 12 && &b[4..8] == b"ftyp" && matches!(&b[8..12], b"avif" | b"avis") {
        return Some("avif");
    }
    if b.len() >= 6 && b.starts_with(&[0, 0, 1, 0]) {
        return Some("ico");
    }
    if b.len() >= 18 && b.starts_with(b"BM") {
        return Some("bmp");
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(512)]).to_ascii_lowercase();
    let t = head.trim_start();
    if (t.starts_with("<svg") || t.starts_with("<?xml")) && t.contains("<svg") {
        return Some("svg");
    }
    None
}

/// Format, natural size and animation of an image body whose format is already known.
pub fn info(body: &[u8], format: &'static str) -> ImageInfo {
    let decoded = if body.len() <= DECODE_CAP {
        // The decoder guards its own panics, but a malformed body must never take the audit down.
        std::panic::catch_unwind(|| decode(body).ok().map(|d| d.size()))
            .ok()
            .flatten()
    } else {
        None
    };
    let size = decoded
        .filter(|(w, h)| *w > 0 && *h > 0)
        .or_else(|| header_size(body, format));
    ImageInfo {
        format,
        width: size.map(|s| s.0),
        height: size.map(|s| s.1),
        animated: animated(body, format),
    }
}

fn be16(b: &[u8], i: usize) -> Option<u16> {
    let s = b.get(i..i.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn le16(b: &[u8], i: usize) -> Option<u16> {
    let s = b.get(i..i.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    let s = b.get(i..i.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn le32(b: &[u8], i: usize) -> Option<u32> {
    let s = b.get(i..i.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le24(b: &[u8], i: usize) -> Option<u32> {
    let s = b.get(i..i.checked_add(3)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], 0]))
}

/// Natural size read from the header of a format the decoder may not support.
pub fn header_size(b: &[u8], format: &str) -> Option<(u32, u32)> {
    match format {
        "png" => {
            if b.get(12..16)? != b"IHDR" {
                return None;
            }
            Some((be32(b, 16)?, be32(b, 20)?))
        }
        "gif" => Some((le16(b, 6)? as u32, le16(b, 8)? as u32)),
        "jpeg" => jpeg_size(b),
        "webp" => webp_size(b),
        "bmp" => {
            let w = le32(b, 18)? as i32;
            let h = le32(b, 22)? as i32;
            Some((w.unsigned_abs(), h.unsigned_abs()))
        }
        "ico" => ico_size(b),
        "avif" => {
            let head = b.get(..b.len().min(4096))?;
            let pos = head.windows(4).position(|w| w == b"ispe")?;
            Some((be32(b, pos + 8)?, be32(b, pos + 12)?))
        }
        _ => None,
    }
}

/// Walk the JPEG marker segments to the first start-of-frame marker.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xD9 || m == 0xDA {
            return None;
        }
        let len = be16(b, i + 2)? as usize;
        if len < 2 {
            return None;
        }
        if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
            let h = be16(b, i + 5)? as u32;
            let w = be16(b, i + 7)? as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

fn webp_size(b: &[u8]) -> Option<(u32, u32)> {
    match b.get(12..16)? {
        b"VP8 " => {
            let w = le16(b, 26)? & 0x3fff;
            let h = le16(b, 28)? & 0x3fff;
            Some((w as u32, h as u32))
        }
        b"VP8L" => {
            let bits = le32(b, 21)?;
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        b"VP8X" => Some((le24(b, 24)? + 1, le24(b, 27)? + 1)),
        _ => None,
    }
}

/// The largest entry of an ICO directory. A zero byte means 256.
fn ico_size(b: &[u8]) -> Option<(u32, u32)> {
    let count = le16(b, 4)? as usize;
    let mut best: Option<(u32, u32)> = None;
    for k in 0..count.min(256) {
        let at = 6 + 16 * k;
        let (Some(&w), Some(&h)) = (b.get(at), b.get(at + 1)) else {
            break;
        };
        let w = if w == 0 { 256 } else { w as u32 };
        let h = if h == 0 { 256 } else { h as u32 };
        if best.is_none_or(|(bw, bh)| w * h > bw * bh) {
            best = Some((w, h));
        }
    }
    best
}

/// Animation flag for the formats that can animate. `None` where the format is not checked.
pub fn animated(b: &[u8], format: &str) -> Option<bool> {
    match format {
        "gif" => gif_frames(b).map(|n| n > 1),
        "png" => png_animated(b),
        "webp" => {
            if b.get(12..16)? == b"VP8X" {
                Some(b.get(20)? & 0x02 != 0)
            } else {
                Some(false)
            }
        }
        "jpeg" => Some(false),
        _ => None,
    }
}

/// Number of image descriptors in a GIF, stopping early once there are two.
fn gif_frames(b: &[u8]) -> Option<usize> {
    let flags = *b.get(10)?;
    let mut p = 13usize;
    if flags & 0x80 != 0 {
        p += 3 * (1usize << ((flags & 7) + 1));
    }
    let mut frames = 0usize;
    loop {
        match *b.get(p)? {
            0x21 => {
                p = skip_subblocks(b, p + 2)?;
            }
            0x2C => {
                frames += 1;
                let lflags = *b.get(p + 9)?;
                p += 10;
                if lflags & 0x80 != 0 {
                    p += 3 * (1usize << ((lflags & 7) + 1));
                }
                // LZW minimum code size.
                p += 1;
                p = skip_subblocks(b, p)?;
                if frames > 1 {
                    return Some(frames);
                }
            }
            _ => return Some(frames),
        }
    }
}

/// Skip a run of GIF data sub-blocks starting at `p`; returns the offset after the terminator.
fn skip_subblocks(b: &[u8], mut p: usize) -> Option<usize> {
    loop {
        let n = *b.get(p)? as usize;
        p += 1;
        if n == 0 {
            return Some(p);
        }
        p += n;
    }
}

/// True when an `acTL` chunk comes before the first `IDAT` (an APNG).
fn png_animated(b: &[u8]) -> Option<bool> {
    let mut p = 8usize;
    loop {
        let len = be32(b, p)? as usize;
        let kind = b.get(p + 4..p + 8)?;
        if kind == b"acTL" {
            return Some(true);
        }
        if kind == b"IDAT" {
            return Some(false);
        }
        p = p.checked_add(12)?.checked_add(len)?;
        if p >= b.len() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_magic_numbers() {
        assert_eq!(format_of(b"\x89PNG\r\n\x1a\nxxxx"), Some("png"));
        assert_eq!(format_of(b"GIF89a......"), Some("gif"));
        assert_eq!(format_of(b"\xFF\xD8\xFF\xE0...."), Some("jpeg"));
        assert_eq!(format_of(b"<svg xmlns='x'></svg>"), Some("svg"));
        assert_eq!(format_of(b"<html><body>no</body></html>"), None);
        assert_eq!(format_of(b""), None);
    }

    #[test]
    fn reads_png_and_gif_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&7u32.to_be_bytes());
        png.extend_from_slice(&9u32.to_be_bytes());
        assert_eq!(header_size(&png, "png"), Some((7, 9)));

        let gif = [b"GIF89a".as_slice(), &[5, 0, 6, 0, 0, 0, 0]].concat();
        assert_eq!(header_size(&gif, "gif"), Some((5, 6)));
    }

    #[test]
    fn reads_jpeg_frame_header() {
        // SOI, APP0 (length 4), SOF0 with height 0x0102 and width 0x0304.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01,
            0x02, 0x03, 0x04,
        ];
        assert_eq!(header_size(&jpeg, "jpeg"), Some((0x0304, 0x0102)));
    }

    #[test]
    fn truncated_headers_return_none() {
        assert_eq!(header_size(b"\x89PNG", "png"), None);
        assert_eq!(header_size(b"GIF8", "gif"), None);
        assert_eq!(header_size(&[0xFF, 0xD8, 0xFF], "jpeg"), None);
        assert_eq!(header_size(b"RIFF\0\0\0\0WEBPVP8", "webp"), None);
    }

    #[test]
    fn gif_with_two_frames_is_animated() {
        let one_frame = |sub: &[u8]| {
            let mut v = vec![0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2];
            v.extend_from_slice(sub);
            v.push(0);
            v
        };
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[1, 0, 1, 0, 0, 0, 0]);
        gif.extend(one_frame(&[1, 0x44]));
        gif.push(0x3B);
        assert_eq!(animated(&gif, "gif"), Some(false));
        let mut two = b"GIF89a".to_vec();
        two.extend_from_slice(&[1, 0, 1, 0, 0, 0, 0]);
        two.extend(one_frame(&[1, 0x44]));
        two.extend(one_frame(&[1, 0x44]));
        two.push(0x3B);
        assert_eq!(animated(&two, "gif"), Some(true));
    }
}
