//! Text decoding for retrieved bytes, with repair.
//!
//! Real sites mislabel their encodings: a header that says UTF-8 over windows-1252 bytes, `iso-8859-1` over windows-1250, a `<meta>`
//! that contradicts the header, a UTF-8 page that embeds a windows-1252 excerpt, text that was UTF-8 once and was decoded as
//! windows-1252 before being served again (`SÃ©an`). `String::from_utf8_lossy` turns all of those into U+FFFD or mojibake without a word.
//!
//! [`decode`] follows the HTML rules for the declared encoding (BOM, then the `Content-Type` charset, then a `<meta>` prescan of the first
//! 1024 bytes) and then REPAIRS what the declaration gets wrong, in this order:
//!
//! 1. A declared single-byte encoding over bytes that are valid UTF-8 with multi-byte sequences is read as UTF-8.
//! 2. A declared UTF-8 over bytes that are not UTF-8 is read per run: valid UTF-8 stays, each invalid byte run is decoded with the legacy
//!    encoding the document's invalid bytes point to (windows-1252 or windows-1250), so a mixed document keeps both halves.
//! 3. An undeclared document that is not UTF-8 is read as windows-1252 unless its bytes show the marks of windows-1250.
//! 4. windows-1252 (or an `iso-8859-1` label, which the Encoding Standard maps to it) over bytes that show the marks of windows-1250 is read as windows-1250.
//! 5. Mojibake (UTF-8 bytes that were read as windows-1252 and encoded again) is undone cluster by cluster when the cluster decodes back to valid UTF-8.
//!
//! The result says how the encoding was chosen and how many runs were repaired, so a caller can report it.

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1250, WINDOWS_1252};

/// How the encoding was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// A byte order mark.
    Bom,
    /// The `charset` of the Content-Type header, used as declared.
    Header,
    /// A `<meta>` declaration, used as declared.
    Meta,
    /// No declaration; the bytes are valid UTF-8.
    Utf8,
    /// No declaration and not UTF-8: chosen from the bytes.
    Detected,
    /// The declaration was contradicted by the bytes and the bytes won.
    Repaired,
}

/// Decoded text and how it was obtained.
#[derive(Debug, Clone)]
pub struct Decoded {
    pub text: String,
    /// The encoding name of the main decoding.
    pub encoding: &'static str,
    pub method: Method,
    /// Invalid-byte runs decoded with a legacy encoding inside a UTF-8 document.
    pub mixed_runs: usize,
    /// Mojibake clusters turned back into the text they were.
    pub mojibake_clusters: usize,
}

impl Decoded {
    /// True when the declaration was overridden or text was repaired.
    pub fn repaired(&self) -> bool {
        self.method == Method::Repaired || self.mixed_runs > 0 || self.mojibake_clusters > 0
    }
}

/// The label of a `charset=` parameter in a Content-Type value or a `<meta>` content attribute.
fn charset_label(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let at = lower.find("charset=")? + "charset=".len();
    let rest =
        s[at..].trim_start_matches(|c: char| c == '"' || c == '\'' || c.is_ascii_whitespace());
    let label: String = rest
        .chars()
        .take_while(|c| !matches!(c, ';' | '"' | '\'' | '>' | '/') && !c.is_ascii_whitespace())
        .collect();
    (!label.is_empty()).then_some(label)
}

/// The charset a `<meta charset>` or `<meta http-equiv=Content-Type content>` in the first 1024 bytes declares.
fn meta_charset(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = &bytes[..bytes.len().min(1024)];
    let lower = head.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].windows(5).position(|w| w == b"<meta") {
        let start = from + p + 5;
        let end = lower[start..]
            .iter()
            .position(|&b| b == b'>')
            .map_or(lower.len(), |e| start + e);
        let tag = String::from_utf8_lossy(&head[start..end]).into_owned();
        let tl = tag.to_ascii_lowercase();
        if let Some(at) = tl.find("charset") {
            let rest = tag[at + "charset".len()..].trim_start();
            if let Some(rest) = rest.strip_prefix('=') {
                let rest = rest
                    .trim_start_matches(|c: char| c == '"' || c == '\'' || c.is_ascii_whitespace());
                let label: String = rest
                    .chars()
                    .take_while(|c| {
                        !matches!(c, ';' | '"' | '\'' | '>' | '/') && !c.is_ascii_whitespace()
                    })
                    .collect();
                if let Some(e) = Encoding::for_label(label.as_bytes()) {
                    // a prescan that names UTF-16 finds an ASCII-compatible document: it is read as UTF-8
                    return Some(if e == UTF_16LE || e == UTF_16BE {
                        UTF_8
                    } else {
                        e
                    });
                }
            }
        }
        from = start;
    }
    None
}

fn is_html(content_type: Option<&str>, body: &[u8]) -> bool {
    match content_type {
        Some(ct) => {
            let c = ct.to_ascii_lowercase();
            c.contains("html")
                || c.contains("xml")
                || (!c.contains("text/plain") && !c.contains("json") && !c.contains("rtf"))
        }
        None => {
            let head = &body[..body.len().min(512)];
            String::from_utf8_lossy(head).contains('<')
        }
    }
}

/// Evidence that single-byte text is windows-1250 and not windows-1252: bytes undefined in windows-1252 (0x81 0x8D 0x8F 0x90 0x9D), and
/// symbols that sit inside words when read as windows-1252 (`£ukasz`, `¯ó³kiewski`, `¹`, `³`, `¿`, `ª`, `º`, ...) which in windows-1250 are letters.
fn windows_1250_marks(bytes: &[u8]) -> (usize, usize) {
    let (t1252, _, _) = WINDOWS_1252.decode(bytes);
    let word_char = |c: char| c.is_alphabetic();
    const SYMBOLS: &str = "¢£¥ªµ¯²³¹º¼½¾¿";
    let chars: Vec<char> = t1252.chars().collect();
    let mut sym = 0usize;
    for (i, &c) in chars.iter().enumerate() {
        if SYMBOLS.contains(c) {
            let prev = i > 0 && word_char(chars[i - 1]);
            let next = i + 1 < chars.len() && word_char(chars[i + 1]);
            if prev || next {
                sym += 1;
            }
        }
    }
    // Hungarian: 0xF5 and 0xD5 are ő and Ő in windows-1250 and õ and Õ in windows-1252, where they are Portuguese. Portuguese text
    // with an õ also has ã (0xE3, 0xC3), which Hungarian never has (it is ă in windows-1250, a Romanian letter), so an õ counts
    // for windows-1250 only when there is no ã. Portuguese with õ and no ã at all (a few words) is still read as windows-1250.
    if !bytes.iter().any(|&b| b == 0xE3 || b == 0xC3) {
        sym += chars.iter().filter(|&&c| c == 'õ' || c == 'Õ').count();
    }
    let undefined_1252 = bytes
        .iter()
        .filter(|b| matches!(b, 0x81 | 0x8D | 0x8F | 0x90 | 0x9D))
        .count();
    // bytes undefined in windows-1250 (0x81 0x83 0x88 0x90 0x98) are evidence against it
    let undefined_1250 = bytes
        .iter()
        .filter(|b| matches!(b, 0x81 | 0x83 | 0x88 | 0x90 | 0x98))
        .count();
    (sym + undefined_1252, undefined_1250)
}

/// windows-1252 or windows-1250 for single-byte `bytes` of unknown encoding.
fn legacy_guess(bytes: &[u8]) -> &'static Encoding {
    let (for_1250, against) = windows_1250_marks(bytes);
    if for_1250 >= 2 && for_1250 > against {
        WINDOWS_1250
    } else {
        WINDOWS_1252
    }
}

/// Decode `bytes` that are windows-1252 / 1250 / UTF-8 mixed: valid UTF-8 runs stay UTF-8, invalid byte runs use `fallback`.
fn decode_mixed(bytes: &[u8], fallback: &'static Encoding) -> (String, usize) {
    let mut out = String::with_capacity(bytes.len());
    let mut runs = 0;
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            let (t, _) = fallback.decode_without_bom_handling(chunk.invalid());
            out.push_str(&t);
            runs += 1;
        }
    }
    (out, runs)
}

/// The bytes of all invalid-UTF-8 runs of `bytes`, concatenated: what the legacy guess is made from.
fn invalid_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    for c in bytes.utf8_chunks() {
        v.extend_from_slice(c.invalid());
    }
    v
}

/// Undo double encoding: a cluster of consecutive non-ASCII characters that are all representable in windows-1252 and whose
/// windows-1252 bytes form valid UTF-8 is replaced by that UTF-8 text.
pub fn repair_mojibake(text: &str) -> (String, usize) {
    if text.is_ascii() {
        return (text.to_string(), 0);
    }
    let mut out = String::with_capacity(text.len());
    let mut cluster = String::new();
    let mut fixed = 0;
    let flush = |cluster: &mut String, out: &mut String, fixed: &mut usize| {
        if cluster.is_empty() {
            return;
        }
        let (bytes, _, had_errors) = WINDOWS_1252.encode(cluster);
        if !had_errors {
            if let Ok(s) = std::str::from_utf8(&bytes) {
                if s != cluster.as_str() {
                    out.push_str(s);
                    *fixed += 1;
                    cluster.clear();
                    return;
                }
            }
        }
        out.push_str(cluster);
        cluster.clear();
    };
    for c in text.chars() {
        if c.is_ascii() {
            flush(&mut cluster, &mut out, &mut fixed);
            out.push(c);
        } else {
            cluster.push(c);
        }
    }
    flush(&mut cluster, &mut out, &mut fixed);
    (out, fixed)
}

/// Decode a retrieved body. `content_type` is the response's Content-Type header value if there is one.
pub fn decode(content_type: Option<&str>, body: &[u8]) -> Decoded {
    let finish = |text: String, enc: &'static str, method: Method, mixed: usize| {
        let (text, moji) = repair_mojibake(&text);
        Decoded {
            text,
            encoding: enc,
            method,
            mixed_runs: mixed,
            mojibake_clusters: moji,
        }
    };
    if let Some((enc, bom)) = Encoding::for_bom(body) {
        let (t, _) = enc.decode_without_bom_handling(&body[bom..]);
        return finish(t.into_owned(), enc.name(), Method::Bom, 0);
    }
    let html = is_html(content_type, body);
    let header = content_type
        .and_then(charset_label)
        .and_then(|l| Encoding::for_label(l.as_bytes()));
    let meta = if html { meta_charset(body) } else { None };
    let (declared, how) = match (header, meta) {
        (Some(h), _) => (Some(h), Method::Header),
        (None, Some(m)) => (Some(m), Method::Meta),
        _ => (None, Method::Utf8),
    };
    let utf8_valid = std::str::from_utf8(body).is_ok();
    let has_high = body.iter().any(|b| *b >= 0x80);
    match declared {
        Some(enc) if enc == UTF_8 => {
            if utf8_valid {
                return finish(String::from_utf8_lossy(body).into_owned(), "UTF-8", how, 0);
            }
            // the header lied. A <meta> that names a different single-byte encoding is the next best evidence.
            if let Some(m) = meta.filter(|m| *m != UTF_8 && m.is_ascii_compatible()) {
                let (t, _, bad) = m.decode(body);
                if !bad {
                    let m = if m == WINDOWS_1252 {
                        legacy_guess(body)
                    } else {
                        m
                    };
                    let (t2, _, _) = m.decode(body);
                    let _ = t;
                    return finish(t2.into_owned(), m.name(), Method::Repaired, 0);
                }
            }
            let fb = legacy_guess(&invalid_bytes(body));
            let (t, runs) = decode_mixed(body, fb);
            finish(
                t,
                if runs > 0 { "UTF-8+legacy" } else { "UTF-8" },
                Method::Repaired,
                runs,
            )
        }
        Some(enc) if enc == WINDOWS_1252 || enc == WINDOWS_1250 => {
            if has_high && utf8_valid {
                return finish(
                    String::from_utf8_lossy(body).into_owned(),
                    "UTF-8",
                    Method::Repaired,
                    0,
                );
            }
            if enc == WINDOWS_1252 && legacy_guess(body) == WINDOWS_1250 {
                let (t, _, _) = WINDOWS_1250.decode(body);
                return finish(t.into_owned(), "windows-1250", Method::Repaired, 0);
            }
            let (t, _, _) = enc.decode(body);
            finish(t.into_owned(), enc.name(), how, 0)
        }
        Some(enc) => {
            let (t, used, _) = enc.decode(body);
            finish(t.into_owned(), used.name(), how, 0)
        }
        None => {
            if utf8_valid {
                return finish(
                    String::from_utf8_lossy(body).into_owned(),
                    "UTF-8",
                    Method::Utf8,
                    0,
                );
            }
            // not UTF-8 and nothing declared: mostly-UTF-8 documents with a legacy excerpt keep their UTF-8 part
            let invalid = invalid_bytes(body);
            let fb = legacy_guess(&invalid);
            let valid_multibyte = body
                .utf8_chunks()
                .map(|c| c.valid().bytes().filter(|b| *b >= 0x80).count())
                .sum::<usize>();
            if valid_multibyte > 0 {
                let (t, runs) = decode_mixed(body, fb);
                return finish(t, "UTF-8+legacy", Method::Detected, runs);
            }
            let (t, _, _) = fb.decode(body);
            finish(t.into_owned(), fb.name(), Method::Detected, 0)
        }
    }
}

/// Decode a body and, when the text was repaired, say so on stderr (one line) so a CLI user is not left guessing.
pub fn decode_reporting(label: &str, content_type: Option<&str>, body: &[u8]) -> String {
    let d = decode(content_type, body);
    if d.repaired() {
        eprintln!(
            "webfold: {label}: text decoded as {} ({:?}); {} mixed-encoding run(s) and {} double-encoded cluster(s) repaired",
            d.encoding, d.method, d.mixed_runs, d.mojibake_clusters
        );
    }
    d.text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cp1252(s: &str) -> Vec<u8> {
        WINDOWS_1252.encode(s).0.into_owned()
    }
    fn cp1250(s: &str) -> Vec<u8> {
        WINDOWS_1250.encode(s).0.into_owned()
    }
    const AU: &str = "Séan Ó Súilleabháin v Bjørn Åkesson: “reasonable grounds” – s 18(1)(a) – (c); § 12 — ‘the Act’…";
    const CZ: &str =
        "Łukasz Żółkiewski a Šimek: „citát“ podle § 12 odst. 3 – Příliš žluťoučký kůň Dvořák";

    #[test]
    fn declared_encodings_are_used() {
        assert_eq!(
            decode(Some("text/html; charset=windows-1252"), &cp1252(AU)).text,
            AU
        );
        assert_eq!(
            decode(Some("text/html; charset=windows-1250"), &cp1250(CZ)).text,
            CZ
        );
        let mut doc = b"<html><head><meta charset=\"windows-1252\"></head><body>".to_vec();
        doc.extend(cp1252(AU));
        assert!(decode(Some("text/html"), &doc).text.contains(AU));
        let mut doc = b"<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1250\"></head><body>".to_vec();
        doc.extend(cp1250(CZ));
        assert!(decode(None, &doc).text.contains(CZ));
    }

    #[test]
    fn hungarian_windows_1250_is_not_read_as_portuguese_windows_1252() {
        let hu = "Kov\u{e1}cs \u{c1}rp\u{e1}d \u{e9}s \u{150}ri Ferenc szerint a \u{201e}szerz\u{151}d\u{e9}s\u{201d} \u{e9}rv\u{e9}nytelen. Gy\u{151}r, T\u{171}zolt\u{f3} utca.";
        assert_eq!(
            decode(Some("text/html; charset=utf-8"), &cp1250(hu)).text,
            hu
        );
        assert_eq!(decode(Some("text/html"), &cp1250(hu)).text, hu);
        // Portuguese keeps its õ: it appears before an e ("põe", "nações")
        let pt = "As nações e as opiniões: ele põe a lição \u{201c}já\u{201d} em ação.";
        assert_eq!(
            decode(Some("text/html; charset=utf-8"), &cp1252(pt)).text,
            pt
        );
    }

    #[test]
    fn mislabelled_encodings_are_repaired() {
        // windows-1252 bytes under a UTF-8 label
        let d = decode(Some("text/html; charset=utf-8"), &cp1252(AU));
        assert_eq!(d.text, AU);
        assert!(d.repaired());
        // windows-1250 bytes under a UTF-8 label and under an iso-8859-1 label
        assert_eq!(
            decode(Some("text/html; charset=utf-8"), &cp1250(CZ)).text,
            CZ
        );
        assert_eq!(
            decode(Some("text/html; charset=iso-8859-1"), &cp1250(CZ)).text,
            CZ
        );
        // iso-8859-1 over windows-1252 bytes is windows-1252 (curly quotes survive)
        assert_eq!(
            decode(Some("text/html; charset=iso-8859-1"), &cp1252(AU)).text,
            AU
        );
        // UTF-8 bytes under a latin1 label
        assert_eq!(
            decode(Some("text/html; charset=iso-8859-1"), AU.as_bytes()).text,
            AU
        );
        // no label at all
        assert_eq!(decode(Some("text/html"), &cp1252(AU)).text, AU);
        assert_eq!(decode(Some("text/html"), &cp1250(CZ)).text, CZ);
        assert_eq!(decode(Some("text/html"), AU.as_bytes()).text, AU);
    }

    #[test]
    fn header_utf8_meta_other_prefers_the_meta_when_the_bytes_are_not_utf8() {
        let mut doc = b"<html><head><meta charset=\"windows-1250\"></head><body>".to_vec();
        doc.extend(cp1250(CZ));
        assert!(decode(Some("text/html; charset=utf-8"), &doc)
            .text
            .contains(CZ));
    }

    #[test]
    fn mixed_utf8_and_windows_1252_keeps_both_halves() {
        let mut doc = "<html><head><meta charset=\"utf-8\"></head><body>Dvořák v Müller <pre>"
            .as_bytes()
            .to_vec();
        doc.extend(cp1252(
            "“reasonable grounds” – s 18(1)(a) – § 12 — Bjørn Åkesson’s…",
        ));
        doc.extend(b"</pre></body></html>");
        let d = decode(Some("text/html; charset=utf-8"), &doc);
        assert!(d.text.contains("Dvořák v Müller"), "{}", d.text);
        assert!(
            d.text
                .contains("“reasonable grounds” – s 18(1)(a) – § 12 — Bjørn Åkesson’s…"),
            "{}",
            d.text
        );
        assert!(d.mixed_runs >= 1);
    }

    #[test]
    fn double_encoded_utf8_is_undone_and_clean_text_is_untouched() {
        let moji: String = AU
            .as_bytes()
            .iter()
            .map(|&b| WINDOWS_1252.decode(&[b]).0.chars().next().unwrap())
            .collect();
        assert_ne!(moji, AU);
        assert_eq!(
            decode(Some("text/html; charset=utf-8"), moji.as_bytes()).text,
            AU
        );
        let moji_cz: String = CZ
            .as_bytes()
            .iter()
            .map(|&b| WINDOWS_1252.decode(&[b]).0.chars().next().unwrap())
            .collect();
        assert_eq!(
            decode(Some("text/html; charset=utf-8"), moji_cz.as_bytes()).text,
            CZ
        );
        for clean in [AU, CZ, "plain ascii", "naïve café — “quoted”"] {
            assert_eq!(repair_mojibake(clean).0, clean);
        }
    }

    #[test]
    fn utf8_bom_and_plain_text_decode() {
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend(AU.as_bytes());
        assert_eq!(decode(None, &b).text, AU);
        assert_eq!(
            decode(Some("text/plain"), &cp1252("Séan\r\n“x”")).text,
            "Séan\r\n“x”"
        );
        assert_eq!(
            decode(
                Some("text/plain; charset=windows-1250"),
                &cp1250("Škoda – „x“")
            )
            .text,
            "Škoda – „x“"
        );
    }
}
