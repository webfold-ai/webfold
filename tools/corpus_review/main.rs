//! Offline conversion of one frozen UTF-8 HTML input with an explicit base URL.
//! Stdout contains the complete Markdown bytes. Diagnostics use stderr.
use html_extractor::{extract, ExtractOptions};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Webfold,
    WebfoldIncludeAria,
    WebfoldIncludeForm,
    WebfoldIncludeAriaAndForm,
    HtmlExtractor,
}

impl Tool {
    fn parse(value: &OsString) -> Result<Self, String> {
        match value.to_str() {
            Some("webfold") => Ok(Self::Webfold),
            Some("webfold-include-aria") => Ok(Self::WebfoldIncludeAria),
            Some("webfold-include-form") => Ok(Self::WebfoldIncludeForm),
            Some("webfold-include-aria-and-form") => Ok(Self::WebfoldIncludeAriaAndForm),
            Some("html-extractor") => Ok(Self::HtmlExtractor),
            _ => Err("TOOL must be webfold, webfold-include-aria, webfold-include-form, webfold-include-aria-and-form or html-extractor".into()),
        }
    }
}

struct Conversion {
    markdown: String,
    diagnostic: Option<String>,
}

fn convert(tool: Tool, html: &str, base: &str) -> Result<Conversion, String> {
    match tool {
        Tool::Webfold => {
            let blocks = webfold::to_blocks(html, base);
            Ok(Conversion {
                markdown: webfold::render(&blocks, None, 1).0,
                diagnostic: None,
            })
        }
        Tool::WebfoldIncludeAria => {
            use webfold::html_extract::{
                to_blocks_with_options, AriaHiddenPolicy, ExtractionOptions,
            };
            let options = ExtractionOptions {
                aria_hidden: AriaHiddenPolicy::IncludeSubtree,
                ..ExtractionOptions::default()
            };
            let blocks = to_blocks_with_options(html, base, &options);
            Ok(Conversion {
                markdown: webfold::render(&blocks, None, 1).0,
                diagnostic: None,
            })
        }
        Tool::WebfoldIncludeForm | Tool::WebfoldIncludeAriaAndForm => {
            use webfold::html_extract::{
                to_blocks_with_options, AriaHiddenPolicy, ExtractionOptions, FormContentPolicy,
            };
            let mut options = ExtractionOptions {
                form_content: FormContentPolicy::IncludeNonControlText,
                ..ExtractionOptions::default()
            };
            if tool == Tool::WebfoldIncludeAriaAndForm {
                options.aria_hidden = AriaHiddenPolicy::IncludeSubtree;
            }
            let blocks = to_blocks_with_options(html, base, &options);
            Ok(Conversion {
                markdown: webfold::render(&blocks, None, 1).0,
                diagnostic: None,
            })
        }
        Tool::HtmlExtractor => {
            let options = ExtractOptions {
                url: Some(base.into()),
                include_metadata: false,
                ..ExtractOptions::default()
            };
            let result = extract(html, &options).map_err(|error| error.to_string())?;
            Ok(Conversion {
                markdown: result.markdown,
                diagnostic: result.error_reason.map(|reason| reason.to_string()),
            })
        }
    }
}

fn run(
    args: &[OsString],
    output: &mut impl Write,
    diagnostics: &mut impl Write,
) -> Result<(), String> {
    if args.len() != 3 {
        return Err("usage: webfold-corpus-review TOOL HTML_PATH BASE_URL".into());
    }
    let tool = Tool::parse(&args[0])?;
    let base = args[2]
        .to_str()
        .filter(|value| !value.trim().is_empty())
        .ok_or("BASE_URL must be a nonempty UTF-8 argument")?;
    let path = Path::new(&args[1]);
    let html = fs::read_to_string(path)
        .map_err(|error| format!("cannot read UTF-8 HTML {}: {error}", path.display()))?;
    let converted = convert(tool, &html, base)?;
    if let Some(reason) = converted.diagnostic {
        writeln!(diagnostics, "html-extractor diagnostic: {reason}")
            .map_err(|error| format!("stderr write failed: {error}"))?;
    }
    output
        .write_all(converted.markdown.as_bytes())
        .map_err(|error| format!("stdout write failed: {error}"))?;
    output
        .flush()
        .map_err(|error| format!("stdout flush failed: {error}"))
}

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let mut output = io::stdout().lock();
    let mut diagnostics = io::stderr().lock();
    match run(&args, &mut output, &mut diagnostics) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(diagnostics, "{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);

    impl Fixture {
        fn write(bytes: &[u8]) -> Self {
            let path = env::temp_dir().join(format!(
                "webfold-corpus-review-{}-{}.html",
                std::process::id(),
                NEXT_FILE.fetch_add(1, Ordering::Relaxed)
            ));
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .expect("new fixture file");
            file.write_all(bytes).expect("write fixture");
            Self(path)
        }

        fn args(&self, tool: &str) -> Vec<OsString> {
            vec![
                tool.into(),
                self.0.clone().into(),
                "https://fixture.test/docs/".into(),
            ]
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn complete_markdown_bytes_and_explicit_base_are_preserved() {
        let fixture = Fixture::write("<p>First α.</p><p><a href='next'>Next</a></p>".as_bytes());
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        run(&fixture.args("webfold"), &mut output, &mut diagnostics).unwrap();
        assert_eq!(
            output,
            "First α.\n\n[Next](https://fixture.test/docs/next)".as_bytes()
        );
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn explicit_aria_mode_retains_only_aria_hidden_dom_text() {
        let fixture = Fixture::write(
            b"<main aria-hidden='true'><p>Literal article body</p><p hidden>Private DOM text</p><script id='data' type='application/json'>{\"content\":\"<p>Private hydration</p>\"}</script></main>",
        );
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        run(&fixture.args("webfold"), &mut output, &mut diagnostics).unwrap();
        assert!(output.is_empty());
        run(
            &fixture.args("webfold-include-aria"),
            &mut output,
            &mut diagnostics,
        )
        .unwrap();
        assert_eq!(output, b"Literal article body");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn form_and_aria_modes_are_explicit_and_orthogonal() {
        let fixture = Fixture::write(
            b"<form aria-hidden='true'><h1>Literal product</h1><p>USD 3.99</p><textarea>Control secret</textarea><script id='data' type='application/json'>{\"content\":\"<p>Hydration secret</p>\"}</script></form>",
        );
        for tool in ["webfold", "webfold-include-aria", "webfold-include-form"] {
            let mut output = Vec::new();
            let mut diagnostics = Vec::new();
            run(&fixture.args(tool), &mut output, &mut diagnostics).unwrap();
            assert!(output.is_empty(), "{tool}: {output:?}");
            assert!(diagnostics.is_empty());
        }
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        run(
            &fixture.args("webfold-include-aria-and-form"),
            &mut output,
            &mut diagnostics,
        )
        .unwrap();
        assert_eq!(output, b"# Literal product\n\nUSD 3.99");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn comparator_uses_real_extraction_and_preserves_successful_empty_results() {
        let html = "<article><h1>Corpus fixture</h1><p>This is the retained article body with enough literal source text for extraction.</p></article>";
        let fixture = Fixture::write(html.as_bytes());
        let options = ExtractOptions {
            url: Some("https://fixture.test/docs/".into()),
            include_metadata: false,
            ..ExtractOptions::default()
        };
        let expected = extract(html, &options).unwrap().markdown;
        assert!(expected.contains("retained article body"));
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        run(
            &fixture.args("html-extractor"),
            &mut output,
            &mut diagnostics,
        )
        .unwrap();
        assert_eq!(output, expected.as_bytes());
        assert!(diagnostics.is_empty());

        let empty = Fixture::write(b"");
        output.clear();
        run(&empty.args("html-extractor"), &mut output, &mut diagnostics).unwrap();
        assert!(output.is_empty());
        assert_eq!(diagnostics, b"html-extractor diagnostic: empty input\n");
    }

    #[test]
    fn invalid_arguments_and_unreadable_inputs_do_not_emit_markdown() {
        let fixture = Fixture::write(b"<p>Valid source</p>");
        let mut invalid = fixture.args("webfold");
        invalid[2] = " ".into();
        let mut missing = fixture.args("webfold");
        missing[1] = "".into();
        let invalid_utf8 = Fixture::write(&[0xff]);
        for args in [
            Vec::new(),
            fixture.args("unknown"),
            invalid,
            missing,
            invalid_utf8.args("webfold"),
            invalid_utf8.args("html-extractor"),
        ] {
            let mut output = Vec::new();
            let mut diagnostics = Vec::new();
            assert!(run(&args, &mut output, &mut diagnostics).is_err());
            assert!(output.is_empty());
        }
    }
}
