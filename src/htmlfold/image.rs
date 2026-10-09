//! JPEG embedding. PDF's `/DCTDecode` filter is defined to accept a JPEG's
//! own DCT-compressed bytes directly — no re-encoding, no decoding needed.
//! The only thing this module has to do is read the file's own SOF (Start Of
//! Frame) marker for width/height/component count, which decides
//! `/ColorSpace` and `/BitsPerComponent`.
//!
//! PNG isn't supported — its pixel data is deflate-compressed *and*
//! per-scanline filtered (adaptive prediction), so embedding it correctly
//! means decoding to raw samples first, a materially larger piece of work
//! than JPEG's "the bytes already are the PDF stream" case. A `<img>`
//! pointing at a `.png` (or anything else non-JPEG) is skipped, not painted
//! — named gap, not silent corruption.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorSpace {
    Gray,
    Rgb,
    Cmyk,
}

pub struct JpegImage {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub color_space: ColorSpace,
}

/// `true` for the two standard JPEG start-of-image byte patterns.
fn is_jpeg(data: &[u8]) -> bool {
    data.len() >= 3 && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF
}

/// Parses just enough of a JFIF/EXIF JPEG's marker stream to find the SOF
/// marker (0xC0..0xCF except the DHT/JPG/DAC marker numbers 0xC4/0xC8/0xCC,
/// which share the range but aren't frame headers) and read width/height/
/// component count from it. Returns `None` for anything that isn't a well-
/// formed JPEG rather than guessing.
pub fn load_jpeg(bytes: Vec<u8>) -> Option<JpegImage> {
    if !is_jpeg(&bytes) {
        return None;
    }
    let mut i = 2usize; // past the SOI marker (FFD8)
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        // Markers with no length-prefixed payload.
        if marker == 0xD8 || marker == 0xD9 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        let is_sof =
            (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC;
        if is_sof {
            // SOF payload: precision(1) height(2) width(2) num_components(1) ...
            let payload = i + 4;
            if payload + 6 > bytes.len() {
                return None;
            }
            let height = u16::from_be_bytes([bytes[payload + 1], bytes[payload + 2]]) as u32;
            let width = u16::from_be_bytes([bytes[payload + 3], bytes[payload + 4]]) as u32;
            let components = bytes[payload + 5];
            let color_space = match components {
                1 => ColorSpace::Gray,
                3 => ColorSpace::Rgb,
                4 => ColorSpace::Cmyk,
                _ => return None,
            };
            return Some(JpegImage {
                bytes,
                width,
                height,
                color_space,
            });
        }
        if marker == 0xDA {
            return None; // start-of-scan reached with no SOF seen — malformed
        }
        i += 2 + seg_len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand-built minimal JPEG: SOI, an SOF0 (baseline) segment declaring
    /// 4x3 RGB, then SOS + a couple of bytes + EOI. Not a real decodable
    /// image (no actual entropy-coded scan data worth mentioning) — this
    /// only exercises the marker walk, which is all `load_jpeg` does.
    fn minimal_jpeg(width: u16, height: u16, components: u8) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8]; // SOI
                                        // SOF0 segment
        out.extend_from_slice(&[0xFF, 0xC0]);
        let sof_len: u16 = 8 + (components as u16) * 3;
        out.extend_from_slice(&sof_len.to_be_bytes());
        out.push(8); // precision
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&width.to_be_bytes());
        out.push(components);
        for c in 0..components {
            out.extend_from_slice(&[c + 1, 0x11, 0]); // id, sampling, quant table
        }
        // SOS (start of scan) — parser should stop here.
        out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
        out.extend_from_slice(&[0x12, 0x34, 0x56]); // fake entropy-coded bytes
        out.extend_from_slice(&[0xFF, 0xD9]); // EOI
        out
    }

    #[test]
    fn parses_dimensions_and_rgb_color_space() {
        let data = minimal_jpeg(400, 300, 3);
        let img = load_jpeg(data).expect("well-formed JPEG must parse");
        assert_eq!(img.width, 400);
        assert_eq!(img.height, 300);
        assert_eq!(img.color_space, ColorSpace::Rgb);
    }

    #[test]
    fn parses_grayscale() {
        let data = minimal_jpeg(10, 10, 1);
        let img = load_jpeg(data).unwrap();
        assert_eq!(img.color_space, ColorSpace::Gray);
    }

    #[test]
    fn rejects_non_jpeg_bytes() {
        assert!(load_jpeg(b"not a jpeg at all".to_vec()).is_none());
        assert!(
            load_jpeg(vec![0x89, b'P', b'N', b'G']).is_none(),
            "PNG magic must not be mistaken for JPEG"
        );
    }

    #[test]
    fn real_jpeg_file_if_present_on_this_machine() {
        // Best-effort: if there's a real JPEG anywhere findable, confirm the
        // marker walk survives a real encoder's output, not just hand-built
        // minimal segments.
        for candidate in ["/usr/share/backgrounds", "/usr/share/pixmaps"] {
            let Ok(entries) = std::fs::read_dir(candidate) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "jpg" || e == "jpeg") {
                    let Ok(bytes) = std::fs::read(&path) else {
                        continue;
                    };
                    let img = load_jpeg(bytes);
                    assert!(img.is_some(), "real JPEG at {path:?} must parse");
                    let img = img.unwrap();
                    assert!(img.width > 0 && img.height > 0);
                    return;
                }
            }
        }
        eprintln!("skipping: no real JPEG found on this machine to test against");
    }
}
