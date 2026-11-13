//! A pre-flight check for PDFs: refuse a file whose Flate streams inflate to an absurd size before any parser inflates them.
//!
//! A PDF of 2 MB can hold a content stream that inflates to 512 MiB of drawing operators (about 1000:1); a parser that inflates it
//! spends minutes and gigabytes on a file that has no text. [`check_inflation`] inflates each `/FlateDecode` stream into a counter
//! (nothing is stored), stops at a budget, and returns the reason. The budget is 256 MiB of inflated data per PDF in total
//! (`WEBFOLD_MAX_INFLATE_MB` changes it); ordinary PDFs inflate to a few times their size.

use std::io::Read;

/// The inflation budget in bytes.
pub fn budget() -> u64 {
    std::env::var("WEBFOLD_MAX_INFLATE_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&mb| mb > 0)
        .unwrap_or(256)
        << 20
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Ok when every Flate stream of `pdf` fits the budget together; Err with a reason otherwise.
pub fn check_inflation(pdf: &[u8]) -> Result<(), String> {
    let limit = budget();
    let mut total: u64 = 0;
    let mut at = 0usize;
    while let Some(s) = find(pdf, b"stream", at) {
        at = s + 6;
        // `endstream` also contains "stream": a real start keyword follows a dictionary's `>>` and precedes CRLF or LF
        if s >= 3 && &pdf[s - 3..s] == b"end" {
            continue;
        }
        let dict_from = s.saturating_sub(600);
        let dict = &pdf[dict_from..s];
        if find(dict, b"FlateDecode", 0).is_none() && find(dict, b"/Fl", 0).is_none() {
            continue;
        }
        let mut start = s + 6;
        if pdf.get(start) == Some(&b'\r') {
            start += 1;
        }
        if pdf.get(start) == Some(&b'\n') {
            start += 1;
        }
        let end = find(pdf, b"endstream", start).unwrap_or(pdf.len());
        let mut dec = flate2::read::ZlibDecoder::new(&pdf[start..end]);
        let mut buf = vec![0u8; 1 << 16];
        loop {
            match dec.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    total += n as u64;
                    if total > limit {
                        return Err(format!(
                            "PDF streams inflate to more than {} MiB (a decompression bomb, or a file far outside normal size); refused before parsing. Set WEBFOLD_MAX_INFLATE_MB to raise the limit",
                            limit >> 20
                        ));
                    }
                }
            }
        }
        at = end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn pdf_with_stream(raw: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        e.write_all(raw).unwrap();
        let z = e.finish().unwrap();
        let mut out = b"%PDF-1.4\n4 0 obj\n<< /Length 0 /Filter /FlateDecode >>\nstream\n".to_vec();
        out.extend(z);
        out.extend(b"\nendstream\nendobj\n%%EOF");
        out
    }

    #[test]
    fn ordinary_pdf_passes() {
        assert!(check_inflation(&pdf_with_stream(b"BT /F1 12 Tf (hello) Tj ET")).is_ok());
        assert!(check_inflation(b"%PDF-1.4 no streams here").is_ok());
    }

    #[test]
    fn a_stream_that_inflates_past_the_budget_is_refused() {
        std::env::set_var("WEBFOLD_MAX_INFLATE_MB", "8");
        let bomb = pdf_with_stream(&vec![b'0'; 16 << 20]);
        assert!(bomb.len() < (1 << 20), "the bomb is small on disk");
        let err = check_inflation(&bomb).unwrap_err();
        assert!(err.contains("more than 8 MiB"), "{err}");
        std::env::remove_var("WEBFOLD_MAX_INFLATE_MB");
    }
}
