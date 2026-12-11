//! Apache and Nginx access-log lines: combined and common log format.
//!
//! Input is read line by line through a bounded reader: a line longer than
//! [`MAX_LINE_BYTES`] is skipped and counted, and a run stops after [`MAX_LINES`] lines. A line
//! that does not parse is counted as malformed, never fatal. A stream that starts with the gzip
//! magic bytes is decompressed; anything else is read as plain text.
//!
//! Optional request time: a decimal number after the user agent is seconds (Nginx
//! `$request_time`); an integer is microseconds (Apache `%D`).

use flate2::read::GzDecoder;
use std::io::{self, BufRead, BufReader, Read};

/// Most lines one run reads, across all inputs.
pub const MAX_LINES: u64 = 5_000_000;
/// Longest line that is parsed. Longer lines are skipped and counted in [`Tally::oversize`].
pub const MAX_LINE_BYTES: usize = 16 * 1024;
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// One parsed request line.
#[derive(Debug, Clone, PartialEq)]
pub struct LogRecord {
    pub ip: String,
    /// Local date as written in the log, `YYYY-MM-DD`.
    pub day: String,
    /// Hour of day as written in the log, 0..=23.
    pub hour: u8,
    pub method: String,
    /// Normalised request path: no query, no fragment, no trailing slash except `/`.
    pub path: String,
    pub status: u16,
    pub bytes: u64,
    pub referer: String,
    pub user_agent: String,
    /// Request time in seconds, when the line carries one.
    pub request_secs: Option<f64>,
}

/// Counts for one run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// Lines read, blank lines and oversize lines included.
    pub lines: u64,
    pub parsed: u64,
    /// Non-blank lines that did not parse.
    pub malformed: u64,
    /// Lines longer than [`MAX_LINE_BYTES`], skipped without being parsed.
    pub oversize: u64,
    /// True when the run stopped at [`MAX_LINES`].
    pub truncated: bool,
}

/// Split off the first whitespace-delimited token. The remainder starts after the spaces that
/// follow it. None when the input is empty.
fn split_token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    match s.find(char::is_whitespace) {
        Some(end) => Some((&s[..end], s[end..].trim_start())),
        None => Some((s, "")),
    }
}

/// A double-quoted field with `\"` and `\\` escapes. Returns the unescaped text and the input
/// after the closing quote.
fn take_quoted(s: &str) -> Option<(String, &str)> {
    let body = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                if let Some((_, escaped)) = chars.next() {
                    out.push(escaped);
                }
            }
            '"' => return Some((out, &body[i + 1..])),
            other => out.push(other),
        }
    }
    None
}

fn month_number(name: &str) -> Option<u8> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS
        .iter()
        .position(|m| m.eq_ignore_ascii_case(name))
        .and_then(|i| u8::try_from(i + 1).ok())
}

/// `10/Oct/2000:13:55:36 -0700` to (`2000-10-10`, 13). The zone is ignored: the date and hour
/// are the ones written in the log.
fn parse_stamp(raw: &str) -> Option<(String, u8)> {
    let (date, time) = raw.split_once(':')?;
    let mut parts = date.split('/');
    let day: u8 = parts.next()?.parse().ok()?;
    let month = month_number(parts.next()?)?;
    let year: u16 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=31).contains(&day) {
        return None;
    }
    let hour: u8 = time.get(..2)?.parse().ok()?;
    if hour > 23 {
        return None;
    }
    Some((format!("{year:04}-{month:02}-{day:02}"), hour))
}

/// `GET /a?b HTTP/1.1` to (`GET`, normalised path). Absolute-form targets keep only the path.
fn parse_request(request: &str) -> Option<(String, String)> {
    let mut parts = request.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    if method.len() > 16 || !method.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let path = if target.starts_with("http://") || target.starts_with("https://") {
        url::Url::parse(target).ok()?.path().to_string()
    } else {
        target.to_string()
    };
    Some((
        method.to_ascii_uppercase(),
        crate::seo_urls::normalise_path(&path),
    ))
}

/// The request time field: seconds when it has a decimal point, microseconds when it is an
/// integer. Anything else is ignored.
fn parse_request_time(raw: &str) -> Option<f64> {
    if raw.is_empty() {
        return None;
    }
    if raw.contains('.') {
        let secs: f64 = raw.parse().ok()?;
        return (secs.is_finite() && secs >= 0.0).then_some(secs);
    }
    let micros: u64 = raw.parse().ok()?;
    Some(micros as f64 / 1_000_000.0)
}

/// Parse one log line (without its line break). None when the line is blank or malformed.
pub fn parse_line(line: &str) -> Option<LogRecord> {
    let line = line.trim();
    let (ip, rest) = split_token(line)?;
    let (_ident, rest) = split_token(rest)?;
    let (_user, rest) = split_token(rest)?;
    let rest = rest.strip_prefix('[')?;
    let close = rest.find(']')?;
    let (day, hour) = parse_stamp(&rest[..close])?;
    let rest = rest[close + 1..].trim_start();
    let (request, rest) = take_quoted(rest)?;
    let (method, path) = parse_request(&request)?;
    let (status_token, rest) = split_token(rest)?;
    let status: u16 = status_token
        .parse()
        .ok()
        .filter(|s| (100..=599).contains(s))?;
    let (bytes_token, rest) = split_token(rest)?;
    let bytes = if bytes_token == "-" {
        0
    } else {
        bytes_token.parse::<u64>().ok()?
    };
    let rest = rest.trim_start();
    let (referer, user_agent, trailing) = if rest.starts_with('"') {
        let (referer, rest) = take_quoted(rest)?;
        let (agent, rest) = take_quoted(rest.trim_start())?;
        (referer, agent, rest.trim())
    } else {
        (String::new(), String::new(), rest.trim())
    };
    Some(LogRecord {
        ip: ip.to_string(),
        day,
        hour,
        method,
        path,
        status,
        bytes,
        referer,
        user_agent,
        request_secs: parse_request_time(trailing),
    })
}

/// One line read by [`next_line`]. Its text is in the buffer the caller passed in.
struct LineRead {
    oversize: bool,
}

/// Read one line into `buf` without its line break. A line over [`MAX_LINE_BYTES`] is drained
/// and reported as oversize, so memory stays bounded. None at the end of the input.
fn next_line(reader: &mut dyn BufRead, buf: &mut Vec<u8>) -> io::Result<Option<LineRead>> {
    buf.clear();
    let mut oversize = false;
    let mut saw_any = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(saw_any.then_some(LineRead { oversize }));
        }
        saw_any = true;
        let (take, done) = match available.iter().position(|&b| b == b'\n') {
            Some(pos) => (pos, true),
            None => (available.len(), false),
        };
        if !oversize {
            if buf.len() + take > MAX_LINE_BYTES {
                oversize = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&available[..take]);
            }
        }
        reader.consume(if done { take + 1 } else { take });
        if done {
            return Ok(Some(LineRead { oversize }));
        }
    }
}

/// Read every line of `raw` (gzip is detected from its first bytes), parse it, and pass each
/// record to `sink`. `tally` accumulates across calls, so several inputs share one line cap.
/// An I/O or decompression error is returned; a malformed line is only counted.
pub fn ingest_reader<R: Read>(
    raw: R,
    tally: &mut Tally,
    sink: &mut dyn FnMut(LogRecord),
) -> io::Result<()> {
    let mut buffered = BufReader::new(raw);
    let is_gzip = buffered.fill_buf()?.starts_with(&GZIP_MAGIC);
    let mut reader: Box<dyn BufRead> = if is_gzip {
        Box::new(BufReader::new(GzDecoder::new(buffered)))
    } else {
        Box::new(buffered)
    };
    let mut buf = Vec::new();
    loop {
        if tally.lines >= MAX_LINES {
            tally.truncated = true;
            break;
        }
        let Some(line) = next_line(&mut *reader, &mut buf)? else {
            break;
        };
        tally.lines += 1;
        if line.oversize {
            tally.oversize += 1;
            continue;
        }
        let text = String::from_utf8_lossy(&buf);
        let text = text.trim_end_matches('\r');
        if text.trim().is_empty() {
            continue;
        }
        match parse_line(text) {
            Some(record) => {
                tally.parsed += 1;
                sink(record);
            }
            None => tally.malformed += 1,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const COMBINED: &str = r#"66.249.66.1 - - [10/Oct/2026:13:55:36 -0700] "GET /blog/post-1/?utm=x HTTP/1.1" 200 2326 "-" "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)""#;

    fn parse_all(text: &str) -> (Vec<LogRecord>, Tally) {
        let mut tally = Tally::default();
        let mut out = Vec::new();
        ingest_reader(text.as_bytes(), &mut tally, &mut |r| out.push(r)).unwrap();
        (out, tally)
    }

    #[test]
    fn combined_line_fields_are_read() {
        let r = parse_line(COMBINED).expect("parses");
        assert_eq!(r.ip, "66.249.66.1");
        assert_eq!(r.day, "2026-10-10");
        assert_eq!(r.hour, 13);
        assert_eq!(r.method, "GET");
        assert_eq!(r.path, "/blog/post-1");
        assert_eq!(r.status, 200);
        assert_eq!(r.bytes, 2326);
        assert_eq!(r.referer, "-");
        assert!(r
            .user_agent
            .starts_with("Mozilla/5.0 (compatible; Googlebot"));
        assert_eq!(r.request_secs, None);
    }

    #[test]
    fn common_format_without_referer_and_agent_parses() {
        let line = r#"10.0.0.7 - frank [10/Oct/2000:13:55:36 -0700] "GET /apache_pb.gif HTTP/1.0" 200 2326"#;
        let r = parse_line(line).expect("parses");
        assert_eq!(r.user_agent, "");
        assert_eq!(r.referer, "");
        assert_eq!(r.path, "/apache_pb.gif");
        assert_eq!(r.bytes, 2326);
    }

    #[test]
    fn quotes_and_escapes_inside_the_agent_are_kept() {
        let line = r#"1.2.3.4 - - [01/Jan/2026:00:00:01 +0000] "GET / HTTP/1.1" 200 - "-" "weird \"quoted\" agent \\ end""#;
        let r = parse_line(line).expect("parses");
        assert_eq!(r.user_agent, r#"weird "quoted" agent \ end"#);
        assert_eq!(r.bytes, 0, "a dash byte count is zero");
    }

    #[test]
    fn ipv6_client_addresses_parse() {
        let line = r#"2001:db8::1 - - [10/Oct/2026:13:55:36 -0700] "GET /a HTTP/2.0" 404 0 "-" "GPTBot/1.1""#;
        let r = parse_line(line).expect("parses");
        assert_eq!(r.ip, "2001:db8::1");
        assert_eq!(r.status, 404);
    }

    #[test]
    fn absolute_form_targets_keep_only_the_path() {
        let line = r#"1.2.3.4 - - [10/Oct/2026:13:55:36 -0700] "GET https://ex.test/x/y?q=1 HTTP/1.1" 301 0 "-" "-""#;
        assert_eq!(parse_line(line).unwrap().path, "/x/y");
    }

    #[test]
    fn request_time_is_seconds_when_decimal_and_microseconds_when_integer() {
        let nginx = format!(r#"{COMBINED} 0.245"#);
        let apache = format!(r#"{COMBINED} 245000"#);
        assert_eq!(parse_line(&nginx).unwrap().request_secs, Some(0.245));
        let micros = parse_line(&apache).unwrap().request_secs.unwrap();
        assert!((micros - 0.245).abs() < 1e-9);
        let junk = format!(r#"{COMBINED} -"#);
        assert_eq!(parse_line(&junk).unwrap().request_secs, None);
    }

    #[test]
    fn malformed_lines_are_none_and_counted_not_fatal() {
        let text = format!(
            "{COMBINED}\n\
             this is not a log line\n\
             1.2.3.4 - - [10/Oct/2026:13:55:36 -0700] \"GET /x HTTP/1.1\" 999 1 \"-\" \"-\"\n\
             1.2.3.4 - - [10/Oct/2026:13:55:36 -0700] \"\\x16\\x03\" 400 1 \"-\" \"-\"\n\
             1.2.3.4 - - [32/Oct/2026:13:55:36 -0700] \"GET /x HTTP/1.1\" 200 1 \"-\" \"-\"\n\
             1.2.3.4 - - [10/Oct/2026:13:55:36 -0700] \"GET /x HTTP/1.1\" 200 1 \"-\"\n\
             \n\
             {COMBINED}\n"
        );
        let (records, tally) = parse_all(&text);
        assert_eq!(records.len(), 2);
        assert_eq!(tally.parsed, 2);
        assert_eq!(tally.malformed, 5);
        assert_eq!(
            tally.lines, 8,
            "three parsed, five malformed, one blank line"
        );
    }

    #[test]
    fn oversize_lines_are_skipped_and_counted() {
        let huge = format!("{COMBINED} {}", "x".repeat(MAX_LINE_BYTES + 10));
        let text = format!("{huge}\n{COMBINED}\n");
        let (records, tally) = parse_all(&text);
        assert_eq!(records.len(), 1);
        assert_eq!(tally.oversize, 1);
        assert_eq!(tally.malformed, 0);
    }

    #[test]
    fn a_last_line_without_newline_is_still_read() {
        let (records, _) = parse_all(COMBINED);
        assert_eq!(records.len(), 1);
    }

    #[test]
    fn invalid_utf8_bytes_do_not_stop_the_run() {
        let mut bytes = COMBINED.as_bytes().to_vec();
        bytes.extend_from_slice(b"\n\xff\xfe bad\n");
        bytes.extend_from_slice(COMBINED.as_bytes());
        let mut tally = Tally::default();
        let mut n = 0;
        ingest_reader(bytes.as_slice(), &mut tally, &mut |_| n += 1).unwrap();
        assert_eq!(n, 2);
        assert_eq!(tally.malformed, 1);
    }

    #[test]
    fn gzip_input_is_detected_and_read() {
        let text = format!("{COMBINED}\n{COMBINED}\n");
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(text.as_bytes()).unwrap();
        let gz = encoder.finish().unwrap();
        let mut tally = Tally::default();
        let mut n = 0;
        ingest_reader(gz.as_slice(), &mut tally, &mut |_| n += 1).unwrap();
        assert_eq!(n, 2);
        assert_eq!(tally.lines, 2);
    }

    #[test]
    fn corrupt_gzip_is_an_error_not_a_count() {
        let bytes = [0x1f_u8, 0x8b, 0x08, 0x00, 0xff, 0xff, 0xff];
        let mut tally = Tally::default();
        let result = ingest_reader(&bytes[..], &mut tally, &mut |_| {});
        assert!(result.is_err());
    }

    #[test]
    fn the_line_cap_stops_the_run_and_sets_truncated() {
        let mut tally = Tally {
            lines: MAX_LINES,
            ..Tally::default()
        };
        let mut n = 0;
        ingest_reader(COMBINED.as_bytes(), &mut tally, &mut |_| n += 1).unwrap();
        assert_eq!(n, 0);
        assert!(tally.truncated);
    }

    #[test]
    fn tally_is_shared_across_inputs() {
        let mut tally = Tally::default();
        let mut n = 0;
        ingest_reader(COMBINED.as_bytes(), &mut tally, &mut |_| n += 1).unwrap();
        ingest_reader(COMBINED.as_bytes(), &mut tally, &mut |_| n += 1).unwrap();
        assert_eq!((n, tally.lines), (2, 2));
    }
}
