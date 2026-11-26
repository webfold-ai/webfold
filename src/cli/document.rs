use crate::arg_val;
use std::io::Read;
use std::path::Path;
use webfold::chunk_markdown;

pub(super) fn read_source(src: &str) -> std::io::Result<(String, String)> {
    read_source_with_timeout(src, "20")
}

pub(super) fn query_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The most bytes a single fetched response may have before the fetch is refused (a page, a document, a sitemap). Pages of the size
/// of a book are 1-5 MiB; 64 MiB keeps every real document and stops an oversized or endless response from taking the process' memory.
/// An operator can change it with `WEBFOLD_MAX_BODY_MB` (a number of MiB).
pub(super) fn max_body_bytes() -> usize {
    std::env::var("WEBFOLD_MAX_BODY_MB")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&mb| mb > 0)
        .unwrap_or(64)
        << 20
}

/// GET `src` with curl (redirects followed, at most 10), returning the body and the final Content-Type. The body is read as it
/// arrives and the transfer is stopped, with an error that says why, once it passes `max_body_bytes()`; the whole transfer
/// is bounded by `timeout` seconds (one fetch, one budget).
fn curl_get(src: &str, timeout: &str) -> std::io::Result<(Vec<u8>, Option<String>, String)> {
    use std::process::{Command, Stdio};
    let cap = max_body_bytes();
    let mut child = Command::new("curl")
        .args([
            "-sL",
            "--max-redirs",
            "10",
            "--max-time",
            timeout,
            "--max-filesize",
            &cap.to_string(),
            "-A",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36",
            "-w",
            "\n%{url_effective}\n%{content_type}",
            src,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!("could not run curl to fetch {src}: {e} — is curl installed and on PATH?"),
            )
        })?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut body: Vec<u8> = Vec::new();
    let mut buf = [0u8; 1 << 16];
    let mut too_big = false;
    loop {
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                body.extend_from_slice(&buf[..n]);
                // the trailer (`\n<content-type>`) is short; anything past cap + 1 KiB is body
                if body.len() > cap + 1024 {
                    too_big = true;
                    let _ = child.kill();
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    let out = child.wait_with_output()?;
    if too_big {
        return Err(std::io::Error::other(format!(
            "response from {src} is larger than the {} MiB limit and was not read further (set WEBFOLD_MAX_BODY_MB to change it)",
            cap >> 20
        )));
    }
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let code = out.status.code();
        let why = match code {
            Some(63) => format!(
                "response is larger than the {} MiB limit (set WEBFOLD_MAX_BODY_MB to change it)",
                cap >> 20
            ),
            Some(47) => {
                "too many redirects (limit 10; a redirect loop or a chain that is too long)"
                    .to_string()
            }
            Some(28) => format!("timed out after {timeout} s"),
            _ => stderr.trim().to_string(),
        };
        return Err(std::io::Error::other(format!(
            "curl failed fetching {src} (exit {}): {why} — check the URL is reachable and well-formed (needs a scheme, host, and follow redirect, no typos)",
            code.map_or_else(|| "signal".to_string(), |c| c.to_string()),
        )));
    }
    // split the trailer off: `\n<final url>\n<content-type>` after the body
    let split_ct = body.iter().rposition(|&b| b == b'\n').unwrap_or(0);
    let ctype = String::from_utf8_lossy(&body[split_ct..])
        .trim()
        .to_string();
    body.truncate(split_ct);
    let split_url = body.iter().rposition(|&b| b == b'\n').unwrap_or(0);
    let final_url = String::from_utf8_lossy(&body[split_url..])
        .trim()
        .to_string();
    body.truncate(split_url);
    let final_url = if final_url.is_empty() {
        src.to_string()
    } else {
        final_url
    };
    Ok((body, (!ctype.is_empty()).then_some(ctype), final_url))
}

/// A local file's bytes, refused with a reason when it is larger than the body limit.
fn read_file_capped(path: &str) -> std::io::Result<Vec<u8>> {
    let cap = max_body_bytes() as u64;
    let len = std::fs::metadata(path)?.len();
    if len > cap {
        return Err(std::io::Error::other(format!(
            "file {path:?} is {} MiB, larger than the {} MiB limit (set WEBFOLD_MAX_BODY_MB to change it)",
            len >> 20,
            cap >> 20
        )));
    }
    std::fs::read(path)
}

pub(super) fn read_source_with_timeout(
    src: &str,
    timeout: &str,
) -> std::io::Result<(String, String)> {
    // (html, base-url). A file path → read it; a URL → fetch via curl. The bytes are decoded with the page's own encoding (header,
    // meta, or detected), with mislabelled, mixed and double-encoded text repaired (src/charset.rs), not as lossy UTF-8.
    if src.starts_with("http://") || src.starts_with("https://") {
        let (body, ctype, final_url) = curl_get(src, timeout)?;
        Ok((
            webfold::charset::decode_reporting(src, ctype.as_deref(), &body),
            final_url,
        ))
    } else {
        let bytes = read_file_capped(src).map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!(
                    "could not read file {src:?}: {e} — check the path exists and is readable, or pass a URL starting with http:// or https:// instead"
                ),
            )
        })?;
        Ok((
            webfold::charset::decode_reporting(src, None, &bytes),
            format!("file://{src}"),
        ))
    }
}

/// Same fetch as `read_source_with_timeout` but returns the raw bytes and the Content-Type
/// instead of decoded text. Used by the EPUB walker: an EPUB is a ZIP container of binary XHTML,
/// and decoding it as text would corrupt the ZIP so the reader could not reopen it.
pub(super) fn read_source_bytes_typed(
    src: &str,
    timeout: &str,
) -> std::io::Result<(Vec<u8>, String, Option<String>)> {
    if src.starts_with("http://") || src.starts_with("https://") {
        let (body, ctype, final_url) = curl_get(src, timeout)?;
        Ok((body, final_url, ctype))
    } else {
        let path = src.strip_prefix("file://").unwrap_or(src);
        read_file_capped(path).map(|b| (b, format!("file://{src}"), None)).map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!(
                    "could not read file {src:?}: {e} — check the path exists and is readable, or pass a URL starting with http:// or https:// instead"
                ),
            )
        })
    }
}

pub(super) fn read_source_bytes_with_timeout(
    src: &str,
    timeout: &str,
) -> std::io::Result<(Vec<u8>, String)> {
    read_source_bytes_typed(src, timeout).map(|(b, base, _)| (b, base))
}

pub(super) fn markdown_source(src: &str, base: Option<&str>) -> Result<(String, String), String> {
    markdown_source_with_options(
        src,
        base,
        &webfold::html_extract::ExtractionOptions::default(),
    )
}

/// [`markdown_source`] with an explicit extraction policy: `IncludeNonControlText` keeps the text of an ordinary
/// form (its controls stay excluded), for pages whose content is wrapped in a form.
pub(super) fn markdown_source_with_options(
    src: &str,
    base: Option<&str>,
    options: &webfold::html_extract::ExtractionOptions,
) -> Result<(String, String), String> {
    if is_ext(
        src,
        &[
            "docx", "docm", "doc", "dot", "pptx", "xlsx", "xlsm", "xls", "xlsb", "odt", "ods",
            "odp", "epub", "rtf", "csv",
        ],
    ) {
        return webfold::document::convert_path(Path::new(src))
            .map(|s| (s, format!("file://{src}")));
    }
    if is_ext(src, &["md", "markdown", "txt"]) {
        return read_file_capped(src)
            .map(|b| {
                (
                    webfold::charset::decode_reporting(src, Some("text/plain"), &b),
                    format!("file://{src}"),
                )
            })
            .map_err(|e| format!("read error: {e}"));
    }
    if is_ext(src, &["pdf"]) {
        return pdf_to_markdown(src)
            .map(|s| (s, format!("pdf://{src}")))
            .map_err(|e| format!("pdffold error: {e}"));
    }
    // A local file is read by what it is, not by its name: a Word 97-2003 file saved without (or
    // with the wrong) extension must not be read as text and fail with a UTF-8 error.
    if !src.starts_with("http://") && !src.starts_with("https://") {
        if let Some(extension) = sniff_binary_document(src) {
            let data = std::fs::read(src).map_err(|e| e.to_string())?;
            return webfold::document::convert_bytes(extension, &data)
                .map(|s| (s, format!("file://{src}")));
        }
    }
    let (html, b) = read_source(src).map_err(|e| format!("fetch error: {e}"))?;
    // Links resolve against, in order: the base given on the command line, the page's own
    // `<base href>` (handled by the extractor), the URL the page declares for itself
    // (`<link rel="canonical">`, `og:url`) and otherwise nothing: a saved page's root-relative
    // links stay as written, never `file:///statistics/...` (the filesystem root).
    let base = match base {
        Some(base) => base.to_string(),
        None if b.starts_with("file://") => declared_page_url(&html).unwrap_or_default(),
        None => b.clone(),
    };
    let blocks = webfold::html_extract::to_blocks_with_options(&html, &base, options);
    let (md, _, _) = webfold::render(&blocks, None, 1);
    Ok((md, if base.is_empty() { b } else { base }))
}

/// The extension of a legacy Word binary when the file starts with the OLE compound-file signature.
fn sniff_binary_document(path: &str) -> Option<&'static str> {
    let mut head = [0u8; 8];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    (head == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]).then_some("doc")
}

/// An absolute http(s) URL a saved page declares for itself: `<link rel="canonical" href>` first,
/// then `<meta property="og:url" content>`.
pub(super) fn declared_page_url(html: &str) -> Option<String> {
    fn attribute(tag: &str, name: &str) -> Option<String> {
        let lower = tag.to_ascii_lowercase();
        let mut from = 0;
        while let Some(at) = lower[from..].find(name) {
            let start = from + at;
            let before_ok = lower[..start]
                .ends_with(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'');
            let rest = tag[start + name.len()..].trim_start();
            if before_ok && rest.starts_with('=') {
                let value = rest[1..].trim_start();
                let (quote, body) = match value.chars().next() {
                    Some(q @ ('"' | '\'')) => (Some(q), &value[1..]),
                    _ => (None, value),
                };
                let end = match quote {
                    Some(q) => body.find(q)?,
                    None => body
                        .find(|c: char| c.is_ascii_whitespace() || c == '>')
                        .unwrap_or(body.len()),
                };
                return Some(body[..end].trim().to_string());
            }
            from = start + name.len();
        }
        None
    }
    let lower = html.to_ascii_lowercase();
    let mut canonical = None;
    let mut og_url = None;
    let mut at = 0;
    while let Some(i) = lower[at..].find('<') {
        let start = at + i;
        let Some(len) = lower[start..].find('>') else {
            break;
        };
        let tag = &html[start..start + len + 1];
        let head = &lower[start..start + len + 1];
        if head.starts_with("<link")
            && attribute(tag, "rel").is_some_and(|r| r.eq_ignore_ascii_case("canonical"))
        {
            canonical = canonical.or_else(|| attribute(tag, "href"));
        } else if head.starts_with("<meta")
            && attribute(tag, "property")
                .or_else(|| attribute(tag, "name"))
                .is_some_and(|p| p.eq_ignore_ascii_case("og:url"))
        {
            og_url = og_url.or_else(|| attribute(tag, "content"));
        }
        at = start + len + 1;
        if lower[at..].starts_with("<body") {
            break;
        }
    }
    canonical
        .into_iter()
        .chain(og_url)
        .find(|u| u.starts_with("http://") || u.starts_with("https://"))
}

pub(super) fn note_cmd(args: &[String]) -> Result<String, String> {
    let source = args
        .get(2)
        .ok_or("usage: webfold note <url-or-file> --vault <dir> [--folder name] [--title text]")?;
    let vault = arg_val(args, "--vault").ok_or("--vault is required")?;
    let folder = arg_val(args, "--folder").unwrap_or_else(|| "Webfold".into());
    let relative = Path::new(&folder);
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("--folder must stay inside the vault".into());
    }
    let (markdown, _) = markdown_source(source, None)?;
    if markdown.trim().is_empty() {
        return Err("empty conversion".into());
    }
    let title = arg_val(args, "--title")
        .or_else(|| {
            markdown
                .lines()
                .find_map(|line| line.strip_prefix("# ").map(str::to_string))
        })
        .unwrap_or_else(|| source.rsplit('/').next().unwrap_or("source").to_string());
    let slug: String = title
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .take(100)
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let slug = if slug.is_empty() { "source" } else { &slug };
    let directory = Path::new(&vault).join(relative);
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let mut path = directory.join(format!("{slug}.md"));
    let mut suffix = 2;
    while path.exists() {
        path = directory.join(format!("{slug}-{suffix}.md"));
        suffix += 1;
    }
    let yaml = |value: &str| {
        format!(
            "\"{}\"",
            value
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace(['\n', '\r'], " ")
        )
    };
    let captured_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let note = format!("---\ntitle: {}\nsource: {}\ncaptured_at_unix: {captured_at}\nconverter: webfold\n---\n\n{markdown}\n", yaml(&title), yaml(source));
    std::fs::write(&path, note).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

fn is_ext(path: &str, exts: &[&str]) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|want| e.eq_ignore_ascii_case(want)))
}

/// Recursively collects every `.html`/`.htm` file under `dir` into `out`. Plain
/// `std::fs::read_dir` recursion, not a new crate dependency — `gather()` above already walks a
/// single directory level this way for `crawl`; this is that same approach made recursive for
/// `search --corpus`, which needs to index a multi-site fixture tree (each site a subdirectory).
pub(super) fn collect_html_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            collect_html_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "html" || e == "htm") {
            out.push(path);
        }
    }
}

/// OCR settings for the fallback: Tesseract languages (`WEBFOLD_OCR_LANG`, default `eng`), the page cap
/// (`WEBFOLD_OCR_MAX_PAGES`, default 20), the longest rendered page edge in pixels (`WEBFOLD_OCR_MAX_DIM`, default 2400; pages x edge^2 x 4 may not exceed
/// 512 MiB) and the wall-clock budget (`WEBFOLD_OCR_TIMEOUT_SECS`, default 120, at most 600).
/// `webfold pdf --ocr-lang L --ocr-max-pages N --ocr-max-dim D --ocr-timeout S` sets them.
fn ocr_options_from_env() -> superdocuments::pdf::OcrOptions {
    let mut o = superdocuments::pdf::OcrOptions::default();
    if let Ok(v) = std::env::var("WEBFOLD_OCR_LANG") {
        if !v.trim().is_empty() {
            o.languages = v;
        }
    }
    if let Some(v) = std::env::var("WEBFOLD_OCR_MAX_PAGES")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        o.max_pages = v;
    }
    if let Some(v) = std::env::var("WEBFOLD_OCR_MAX_DIM")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        o.max_image_dimension = v;
    }
    if let Some(v) = std::env::var("WEBFOLD_OCR_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        o.timeout = std::time::Duration::from_secs(v);
    }
    o
}

/// Convert a PDF, running OCR (Poppler + Tesseract) where the page rule calls for it: on a page with no
/// text and on a scan whose only text is a stamp (images cover half the page or more and fewer than
/// 0.4 alphanumeric characters per 1000 pt² of text). Born-digital pages keep their native text.
pub(super) fn pdf_to_markdown(path: &str) -> std::io::Result<String> {
    pdf_to_markdown_opts(path, true)
}

/// The legacy `pdffold` override, if one was asked for explicitly.
///
/// `pdffold` is retired and is not on any PATH we control. Two things used to make that fatal for
/// every PDF:
///
/// 1. the override was *implicit* — a `pdffold/Cargo.toml` beside the **compile-time** manifest dir
///    counted, so whether PDFs worked depended on where and when the binary was built, and a stale
///    sibling clone was enough to switch the whole PDF path over;
/// 2. once switched, `superdocuments::pdf::to_markdown_with_manifest` falls through to
///    `Command::new("pdffold")` when no override resolves, so the conversion failed with
///    "set PDFFOLD_BIN or clone pdffold beside webfold" and the caller returned the **raw bytes**.
///
/// So the override is now opt-in and must be non-empty, and [`pdf_to_markdown_opts`] treats its
/// failure as a reason to use the native extractor rather than as the end of the attempt.
///
/// The lookup is a parameter so the rule is testable without racing the process environment.
fn pdf_legacy_override_from(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<Option<std::path::PathBuf>> {
    let non_empty = |name: &str| lookup(name).filter(|v| !v.is_empty());
    if non_empty("PDFFOLD_BIN").is_some() {
        // `None` manifest: `to_markdown_with_manifest` runs PDFFOLD_BIN itself.
        return Some(None);
    }
    non_empty("PDFFOLD_MANIFEST").map(|m| Some(std::path::PathBuf::from(m)))
}

/// [`pdf_to_markdown`] with OCR switchable. With `ocr` false (`webfold pdf --no-ocr`) neither
/// `pdftoppm` nor `tesseract` is started: the native text layer is returned as it is, and a note on
/// stderr names the pages the page rule would have sent to OCR.
pub(super) fn pdf_to_markdown_opts(path: &str, ocr: bool) -> std::io::Result<String> {
    if let Some(manifest) = pdf_legacy_override_from(|name| std::env::var_os(name)) {
        // An explicitly configured pdffold is tried first, and its failure is not the answer: the
        // native extractor below is the floor, so a missing or broken pdffold costs a note, not the
        // document.
        match superdocuments::pdf::to_markdown_with_manifest(path, manifest.as_deref()) {
            Ok(markdown) => return Ok(markdown),
            Err(e) => eprintln!(
                "webfold: the configured pdffold override failed ({e}); using the native PDF extractor"
            ),
        }
    }
    {
        let file = std::fs::File::open(path)?;
        if file.metadata()?.len() > superdocuments::pdf::MAX_PDF_BYTES as u64 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "PDF exceeds size limit",
            ));
        }
        let mut bytes = Vec::new();
        file.take(superdocuments::pdf::MAX_PDF_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        webfold::pdf_guard::check_inflation(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let expanded = match crate::pdf_objstm::expand_object_streams(&bytes) {
            Ok(expanded) => expanded,
            // Not repairable: with OCR off the original bytes get one native attempt below.
            Err(_) if !ocr => bytes,
            Err(_) => {
                return superdocuments::pdf::extract_file_with_ocr_options(
                    path,
                    &ocr_options_from_env(),
                )
            }
        };
        if ocr {
            // The page rule (superdocuments::pdf::page_profile) decides per page; the repaired bytes
            // give the native text, the original file is what gets rendered for OCR.
            return superdocuments::pdf::extract_bytes_with_ocr_options(
                path,
                &expanded,
                &ocr_options_from_env(),
            );
        }
        // A PDF the native parser cannot read is an error here, not an empty result.
        let markdown = superdocuments::pdf::extract_markdown(&expanded)?;
        let pages =
            superdocuments::pdf::page_profile::pages_needing_ocr(&expanded).unwrap_or_default();
        if !pages.is_empty() {
            let list = pages
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            eprintln!(
                "webfold: OCR is off (--no-ocr); {} page(s) have no usable text layer and were not read: {list}",
                pages.len()
            );
        }
        Ok(markdown)
    }
}

pub(super) fn print_chunks(label: &str, md: &str, size: usize, jsonl: bool) {
    let chunks = chunk_markdown(md, size);
    eprintln!("  chunks: {} at {} bytes target", chunks.len(), size);
    for (i, c) in chunks.iter() {
        let body = c.as_str(md);
        if jsonl {
            println!(
                "{{\"source\":\"{}\",\"chunk\":{},\"start\":{},\"end\":{},\"text\":\"{}\"}}",
                json_escape(label),
                i,
                c.start,
                c.end,
                json_escape(body)
            );
        } else {
            println!(
                "\n===== {label} :: chunk {i} [{}..{}] =====\n{body}",
                c.start, c.end
            );
        }
    }
}

pub(super) fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub(super) fn emit_markdown_or_chunks(
    label: &str,
    md: &str,
    chunk_size: Option<usize>,
    jsonl: bool,
    heading: bool,
) {
    use std::io::Write;
    if let Some(size) = chunk_size {
        print_chunks(label, md, size, jsonl);
    } else if heading {
        let _ = writeln!(std::io::stdout(), "\n===== {label} =====\n{md}");
    } else {
        let _ = writeln!(std::io::stdout(), "{md}");
    }
}

#[cfg(test)]
mod pdf_legacy_tests {
    use super::pdf_legacy_override_from;
    use std::ffi::OsString;

    fn look(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn no_override_means_the_native_extractor() {
        assert!(pdf_legacy_override_from(look(&[])).is_none());
    }

    #[test]
    fn empty_values_do_not_count_as_an_override() {
        assert!(pdf_legacy_override_from(look(&[("PDFFOLD_BIN", "")])).is_none());
        assert!(pdf_legacy_override_from(look(&[("PDFFOLD_MANIFEST", "")])).is_none());
    }

    #[test]
    fn explicit_bin_is_an_override_with_no_manifest() {
        let got = pdf_legacy_override_from(look(&[("PDFFOLD_BIN", "/opt/pdffold")]));
        assert!(
            matches!(got, Some(None)),
            "expected an override without a manifest, got {got:?}"
        );
    }

    #[test]
    fn explicit_manifest_is_carried_through() {
        let got = pdf_legacy_override_from(look(&[("PDFFOLD_MANIFEST", "/x/pdffold/Cargo.toml")]));
        match got {
            Some(Some(p)) => assert_eq!(p.to_string_lossy(), "/x/pdffold/Cargo.toml"),
            other => panic!("expected a manifest override, got {other:?}"),
        }
    }

    #[test]
    fn a_sibling_pdffold_clone_is_not_an_override() {
        // The old behaviour consulted `pdffold/Cargo.toml` beside the compile-time manifest dir.
        // Nothing in the environment can express that any more: only the two variables do.
        assert!(pdf_legacy_override_from(look(&[])).is_none());
    }
}
