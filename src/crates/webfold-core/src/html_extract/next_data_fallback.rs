//! Conservative lexical fallback for flat scalar `pageProps` payloads.
//! This is not a general JSON parser and deliberately declines nested fields.

pub(super) fn flat_page(json: &str) -> Option<&str> {
    let bytes = json.as_bytes();
    let root = bytes.iter().position(|byte| !byte.is_ascii_whitespace())?;
    if bytes.get(root) != Some(&b'{') {
        return None;
    }
    let props = member_value(bytes, root, b"pageProps")
        .or_else(|| {
            member_value(bytes, root, b"props").and_then(|at| member_value(bytes, at, b"pageProps"))
        })
        .unwrap_or(root);
    if bytes.get(props) != Some(&b'{') {
        return None;
    }
    let start = props;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for (offset, &byte) in bytes[start..].iter().enumerate() {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'{' if depth == 0 => depth = 1,
            b'{' | b'[' => return None,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&json[start..start + offset + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

fn member_value(bytes: &[u8], object: usize, wanted: &[u8]) -> Option<usize> {
    if bytes.get(object) != Some(&b'{') {
        return None;
    }
    let mut i = object + 1;
    loop {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) || bytes.get(i) == Some(&b',') {
            i += 1;
        }
        if bytes.get(i) != Some(&b'"') {
            return None;
        }
        let key_start = i + 1;
        let key_end = string_end(bytes, i)?;
        let key_matches = &bytes[key_start..key_end] == wanted;
        i = key_end + 1;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if key_matches {
            return Some(i);
        }
        i = value_end(bytes, i)?;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if bytes.get(i) == Some(&b'}') {
            return None;
        }
    }
}

fn string_end(bytes: &[u8], quote: usize) -> Option<usize> {
    let mut i = quote + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'"' {
            return Some(i);
        } else {
            i += 1;
        }
    }
    None
}

fn value_end(bytes: &[u8], start: usize) -> Option<usize> {
    let first = *bytes.get(start)?;
    if first == b'"' {
        return Some(string_end(bytes, start)? + 1);
    }
    if first == b'{' || first == b'[' {
        let mut stack = vec![if first == b'{' { b'}' } else { b']' }];
        let mut i = start + 1;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => i = string_end(bytes, i)? + 1,
                b'{' => {
                    if stack.len() >= 64 {
                        return None;
                    }
                    stack.push(b'}');
                    i += 1;
                }
                b'[' => {
                    if stack.len() >= 64 {
                        return None;
                    }
                    stack.push(b']');
                    i += 1;
                }
                b'}' | b']' if stack.last() == Some(&bytes[i]) => {
                    stack.pop();
                    i += 1;
                    if stack.is_empty() {
                        return Some(i);
                    }
                }
                _ => i += 1,
            }
        }
        return None;
    }
    let mut i = start;
    while i < bytes.len() && !matches!(bytes[i], b',' | b'}' | b']') {
        i += 1;
    }
    Some(i)
}
