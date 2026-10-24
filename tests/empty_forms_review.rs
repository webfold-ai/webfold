use webfold::{render, to_blocks};

fn markdown(html: &str) -> String {
    render(&to_blocks(html, "https://example.test/login"), None, 1).0
}

#[test]
fn captured_site_wrapper_keeps_login_text_without_input_values() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-11/input.html"
    ));
    for literal in ["用戶登入", "密碼：", "忘記密碼？", "重設密碼"] {
        assert!(
            md.contains(literal),
            "missing captured login text: {literal}"
        );
    }
    assert!(!md.contains("__VIEWSTATE"));
    assert!(!md.contains("__EVENTVALIDATION"));
}

#[test]
fn multipart_post_wrapper_keeps_text_and_links_with_exclusions() {
    let md = markdown("<form id='FORM' method='POST' enctype='MULTIPART/FORM-DATA'><header>Site menu</header><nav>Navigation secret</nav><div hidden>Hidden secret</div><h1>Sign in</h1><label>Password</label><input value='Input secret'><p><a href='/reset'>Reset password</a></p><button>Button secret</button></form><p>After form</p>");
    assert_eq!(
        md,
        "# Sign in\n\nPassword\n\n[Reset password](https://example.test/reset)\n\nAfter form"
    );
    for excluded in [
        "Site menu",
        "Navigation secret",
        "Hidden secret",
        "Input secret",
        "Button secret",
    ] {
        assert!(!md.contains(excluded), "excluded text leaked: {excluded}");
    }
}

#[test]
fn similarly_named_forms_do_not_gain_wrapper_authority() {
    for attrs in [
        "id='Form' method='get' enctype='multipart/form-data'",
        "id='Form' method='post'",
        "id='Form-other' method='post' enctype='multipart/form-data'",
    ] {
        assert_eq!(
            markdown(&format!(
                "<form {attrs}><p>Form secret</p></form><p>Outside</p>"
            )),
            "Outside"
        );
    }
    assert_eq!(markdown("<div hidden><form id='Form' method='post' enctype='multipart/form-data'><p>Hidden wrapper secret</p></form></div><p>Outside</p>"), "Outside");
}
