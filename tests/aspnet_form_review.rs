//! ASP.NET Web Forms wraps the whole page, chrome and content, in one server form. The form-content policy excludes the text of an
//! ordinary form (a login, a checkout: `form_content_policy_review`), so a page like this must be recognised as the page's own form
//! or it extracts to nothing. Every real Web Forms form carries one of the signals below; an ordinary form carries none.

use webfold::html_extract::{render, to_blocks};

const BASE: &str = "https://example.test/";

fn page(form_open: &str) -> String {
    format!(
        r#"<html><head><title>Register</title></head><body>{form_open}
<input type="hidden" name="__EVENTTARGET" id="__EVENTTARGET" value="" /><input type="hidden" name="__VIEWSTATE" id="__VIEWSTATE" value="/wEPDwUK" />
<div id="header"><a href="/">Home</a></div>
<h1>Instrument register</h1>
<p>Results: 5,200 records (page 1 of 260). Each record is an instrument made under the Act and published on the register.</p>
<table><tr><th>ID</th><th>Title</th></tr><tr><td>REC-00001</td><td>Water Standards Instrument 00001</td></tr><tr><td>REC-00002</td><td>Road Standards Instrument 00002</td></tr></table>
<input type="submit" name="btnSearch" value="Search" />
</form></body></html>"#
    )
}

fn markdown(html: &str) -> String {
    render(&to_blocks(html, BASE), None, 1).0
}

#[test]
fn a_whole_page_inside_the_server_form_keeps_its_content_whichever_signal_marks_the_form() {
    for open in [
        r#"<form method="post" action="./Search.aspx" id="aspnetForm">"#,
        r#"<form name="form1" method="post" action="./" id="form1">"#,
        r#"<form method="post" action="./Search" id="frmMain" onsubmit="javascript:return WebForm_OnSubmit();">"#,
        r#"<form method="post" action="/Search.aspx?id=7" id="main">"#,
        r#"<form method="post" action="/Search" id="main" runat="server">"#,
    ] {
        let output = markdown(&page(open));
        for expected in [
            "Instrument register",
            "REC-00001",
            "Road Standards Instrument 00002",
            "page 1 of 260",
        ] {
            assert!(
                output.contains(expected),
                "{open}: missing {expected:?} in {output}"
            );
        }
        assert!(
            !output.contains("__VIEWSTATE") && !output.contains("/wEPDwUK"),
            "{open}: hidden control values must not render: {output}"
        );
    }
}

#[test]
fn an_ordinary_form_with_the_same_content_stays_excluded() {
    let output = markdown(&page(
        r#"<form method="post" action="/checkout" id="checkout">"#,
    ));
    assert!(!output.contains("REC-00001"), "{output}");
}
