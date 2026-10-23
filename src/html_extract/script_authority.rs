fn script_trivia(mut input: &str) -> Option<&str> {
    loop {
        input = input.trim_start_matches(|ch: char| ch.is_ascii_whitespace());
        if let Some(comment) = input.strip_prefix("//") {
            input = comment.find(['\r', '\n']).map_or("", |end| &comment[end..]);
        } else if let Some(comment) = input.strip_prefix("/*") {
            input = &comment[comment.find("*/")? + 2..];
        } else if input.starts_with("<!--") || input.starts_with("-->") {
            return None;
        } else {
            return Some(input);
        }
    }
}

// Admit only a standalone JSON object assigned to the supported Remix name.
pub(super) fn remix_assignment_json(script: &str) -> Option<&str> {
    assignment_json(script, &["__remixContext"])
}

// Admit only a script that is exactly `[var|let|const] [window.]NAME = {json};` for one of `names`.
// Anything else (an IIFE, a call, a second statement) is refused: the payload is data or nothing.
pub(super) fn assignment_json<'a>(script: &'a str, names: &[&str]) -> Option<&'a str> {
    let mut rest = script_trivia(script)?;
    let declaration = ["var", "let", "const"].iter().any(|keyword| {
        rest.strip_prefix(keyword).is_some_and(|after| {
            after
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_whitespace)
        })
    });
    if declaration {
        let end = rest.find(char::is_whitespace)?;
        rest = script_trivia(&rest[end..])?;
    }
    let windowed = rest.strip_prefix("window.");
    if windowed.is_some() && declaration {
        return None;
    }
    let named = windowed.unwrap_or(rest);
    rest = names.iter().find_map(|name| named.strip_prefix(name))?;
    rest = script_trivia(rest)?.strip_prefix('=')?;
    rest = script_trivia(rest)?;
    if !rest.starts_with('{') {
        return None;
    }
    #[cfg(feature = "native")]
    let end = {
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<serde_json::Value>();
        if !values.next()?.ok()?.is_object() {
            return None;
        }
        values.byte_offset()
    };
    #[cfg(not(feature = "native"))]
    let end = balanced_json_object_end(rest)?;
    let tail = script_trivia(&rest[end..])?;
    let tail = tail.strip_prefix(';').unwrap_or(tail);
    script_trivia(tail)?.is_empty().then_some(&rest[..end])
}

#[cfg(not(feature = "native"))]
fn balanced_json_object_end(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    if bytes.first() != Some(&b'{') {
        return None;
    }
    let mut stack = Vec::with_capacity(16);
    let mut i = 0;
    let mut quoted = false;
    while i < bytes.len() {
        let byte = bytes[i];
        if quoted {
            if byte == b'\\' {
                i += 2;
                continue;
            }
            if byte == b'"' {
                quoted = false;
            }
        } else {
            match byte {
                b'"' => quoted = true,
                b'{' | b'[' => {
                    if stack.len() >= 64 {
                        return None;
                    }
                    stack.push(byte);
                }
                b'}' | b']' => {
                    let opening = stack.pop()?;
                    if !matches!((opening, byte), (b'{', b'}') | (b'[', b']')) {
                        return None;
                    }
                    if stack.is_empty() {
                        return Some(i + 1);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

// Admit a sequence of literal calls to the supported global RSC channel.
// Other code or another receiver refuses the script; JavaScript is not executed.
pub(super) fn is_rsc_script(script: &str) -> bool {
    #[cfg(feature = "native")]
    {
        rsc_chunks(script).is_some()
    }
    #[cfg(not(feature = "native"))]
    {
        let _ = script;
        false
    }
}

#[cfg(feature = "native")]
pub(super) fn rsc_chunks(script: &str) -> Option<Vec<String>> {
    if script.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut rest = script_trivia(script)?;
    let mut chunks = Vec::new();
    let mut calls = 0;
    while !rest.is_empty() {
        calls += 1;
        if calls > 4096 {
            return None;
        }
        let prefix = [
            "self.__next_f.push",
            "__next_f.push",
            "(self.__next_f=self.__next_f||[]).push",
            "(self.__next_f = self.__next_f || []).push",
        ]
        .iter()
        .find(|prefix| rest.starts_with(**prefix))?;
        rest = script_trivia(&rest[prefix.len()..])?.strip_prefix('(')?;
        rest = script_trivia(rest)?;
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<serde_json::Value>();
        let value = values.next()?.ok()?;
        let fields = value.as_array()?;
        if fields.len() == 2 && fields[0].as_u64() == Some(1) {
            chunks.push(fields[1].as_str()?.to_owned());
        } else if fields.len() != 1 || fields[0].as_u64() != Some(0) {
            return None;
        }
        rest = script_trivia(&rest[values.byte_offset()..])?.strip_prefix(')')?;
        rest = script_trivia(rest)?;
        if let Some(tail) = rest.strip_prefix(';') {
            rest = script_trivia(tail)?;
        } else if !rest.is_empty() {
            return None;
        }
    }
    (calls > 0).then_some(chunks)
}

#[cfg(feature = "native")]
pub(super) fn rsc_json_record(chunk: &str) -> Option<&str> {
    let (id, payload) = chunk.split_once(':')?;
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let payload = payload.trim_start_matches(|ch: char| ch.is_ascii_whitespace());
    payload.starts_with(['[', '{']).then_some(payload)
}
