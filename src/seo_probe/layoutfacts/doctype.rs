//! The document type declaration of the served HTML, and whether it selects quirks mode.
//!
//! The quirks decision follows the HTML standard, section 13.2.6.4.1 ("The initial insertion mode"),
//! which lists the doctypes that set quirks mode: a name other than `html`, an exact or prefix match on
//! a quirky public identifier, the IBM system identifier, and the HTML 4.01 frameset and transitional
//! identifiers with no system identifier. Those two are limited-quirks, not quirks, when a system
//! identifier is present; limited-quirks is treated as not quirks here.
//!
//! The identifier lists were written from memory of that section and have not been checked against the
//! published text in this repository.

use super::DoctypeFact;

/// Public identifiers (lower-case) that select quirks mode when they are exactly this.
/// Section 13.2.6.4.1 of the HTML standard ("The initial insertion mode").
const QUIRKS_PUBLIC_EXACT: [&str; 3] = [
    "-//w3o//dtd w3 html strict 3.0//en//",
    "-/w3c/dtd html 4.0 transitional/en",
    "html",
];

/// Public identifiers (lower-case) that select quirks mode by prefix.
/// Section 13.2.6.4.1 of the HTML standard ("The initial insertion mode").
const QUIRKS_PUBLIC_PREFIXES: [&str; 55] = [
    "+//silmaril//dtd html pro v0r11 19970101//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

/// Public identifiers that select quirks mode only when no system identifier follows them, and
/// limited-quirks mode when one does. Section 13.2.6.4.1 of the HTML standard ("The initial insertion mode").
const LIMITED_QUIRKS_PREFIXES: [&str; 2] = [
    "-//w3c//dtd html 4.01 frameset//",
    "-//w3c//dtd html 4.01 transitional//",
];

/// The system identifier that selects quirks mode.
const QUIRKS_SYSTEM_ID: &str = "http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd";

/// The doctype of `html`, when it starts with one (comments and whitespace may come first). `None`
/// when there is none or it never closes.
pub(super) fn doctype(html: &str) -> Option<DoctypeFact> {
    let mut rest = html.trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start();
        match rest.strip_prefix("<!--") {
            Some(after) => rest = after.split_once("-->")?.1,
            None => break,
        }
    }
    let keyword = rest.get(..9)?;
    if !keyword.eq_ignore_ascii_case("<!doctype") {
        return None;
    }
    let body = &rest[9..];
    let end = body.find('>')?;
    let tokens = tokens(&body[..end]);

    let name = tokens.first().cloned().unwrap_or_default();
    let mut public_id = String::new();
    let mut system_id = String::new();
    match tokens.get(1).map(|t| t.to_ascii_lowercase()).as_deref() {
        Some("public") => {
            public_id = tokens.get(2).cloned().unwrap_or_default();
            system_id = tokens.get(3).cloned().unwrap_or_default();
        }
        Some("system") => system_id = tokens.get(2).cloned().unwrap_or_default(),
        _ => {}
    }
    let quirks_mode = quirks(&name, &public_id, &system_id);
    Some(DoctypeFact {
        name,
        public_id,
        system_id,
        quirks_mode,
    })
}

fn quirks(name: &str, public_id: &str, system_id: &str) -> bool {
    if !name.eq_ignore_ascii_case("html") {
        return true;
    }
    let public = public_id.to_ascii_lowercase();
    if public.is_empty() && system_id.is_empty() {
        return false;
    }
    if system_id.eq_ignore_ascii_case(QUIRKS_SYSTEM_ID) {
        return true;
    }
    if QUIRKS_PUBLIC_EXACT.contains(&public.as_str())
        || QUIRKS_PUBLIC_PREFIXES.iter().any(|p| public.starts_with(p))
    {
        return true;
    }
    LIMITED_QUIRKS_PREFIXES
        .iter()
        .any(|p| public.starts_with(p))
        && system_id.is_empty()
}

/// Splits the inside of a doctype into words, with quoted strings (either quote) as one word each.
fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'');
        match quote {
            Some(q) => {
                let inner = &rest[1..];
                match inner.find(q) {
                    Some(e) => {
                        out.push(inner[..e].to_string());
                        rest = inner[e + 1..].trim_start();
                    }
                    None => {
                        out.push(inner.to_string());
                        break;
                    }
                }
            }
            None => {
                let e = rest.find(char::is_whitespace).unwrap_or(rest.len());
                out.push(rest[..e].to_string());
                rest = rest[e..].trim_start();
            }
        }
    }
    out
}
