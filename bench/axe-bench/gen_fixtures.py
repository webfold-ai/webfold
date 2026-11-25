"""The axe-core bench fixtures: one page per axe-core 4.14.0 rule, built to break that rule.

Every rule of axe-core 4.14.0 (105 of them) gets a fixture directory `fixtures/<rule-id>/` with
one `index.html`, and — where the rule can pass — a second directory `fixtures/<rule-id>-pass/`
with a page that satisfies it. The pages are synthetic: a small template, one planted condition
each. They are generated, not committed, and the generator is deterministic: the same tree every
time.

The rule set is the one webfold's port implements (`src/lighthouse/axe/rule_ids.json` in the
webfold repository, generated from axe-core's own rule descriptors). `EXPECTED_RULES` below is
that list, written out so the bench fails loudly when a rule is added to the port and the bench
is not updated.

Each entry says:
  body      the fragment that breaks the rule (inside the page's `<main>`, unless `opts` says
            otherwise)
  pass      the fragment that satisfies it (None: the rule has nothing to select on the clean
            page, so the clean page is the passing page)
  expect    what axe-core must say about the breaking page: "violation" for the rules axe can
            fail, "incomplete" for the rules axe reports as "needs review" (it never fails
            them) and "not-applicable" for the rules axe cannot apply to the page at all
  note      one line on what the fixture plants, for the report

The page options (`opts`) are the few rules that need something other than a fragment:
  wrap="body"      the fragment goes straight into `<body>` (landmark rules)
  html_attrs       the `<html>` attributes (language rules)
  title            the `<title>` text (empty: no title element at all)
  doctype=False    no doctype
  head             extra `<head>` markup (meta, style)
"""
from __future__ import annotations

import json
import struct
from pathlib import Path

# The rules axe-core 4.14.0 ships, and webfold's port implements. Written out here so the bench
# can prove it covers every one of them.
EXPECTED_RULES = [
    "accesskeys", "area-alt", "aria-allowed-attr", "aria-allowed-role", "aria-braille-equivalent",
    "aria-command-name", "aria-conditional-attr", "aria-deprecated-role", "aria-dialog-name",
    "aria-hidden-body", "aria-hidden-focus", "aria-input-field-name", "aria-meter-name",
    "aria-progressbar-name", "aria-prohibited-attr", "aria-required-attr",
    "aria-required-children", "aria-required-parent", "aria-roledescription", "aria-roles",
    "aria-tab-name", "aria-text", "aria-toggle-field-name", "aria-tooltip-name",
    "aria-treeitem-name", "aria-valid-attr-value", "aria-valid-attr", "audio-caption",
    "autocomplete-valid", "avoid-inline-spacing", "blink", "button-name", "bypass",
    "color-contrast-enhanced", "color-contrast", "css-orientation-lock", "definition-list",
    "dlitem", "document-title", "duplicate-id-active", "duplicate-id-aria", "duplicate-id",
    "empty-heading", "empty-table-header", "focus-order-semantics", "form-field-multiple-labels",
    "frame-focusable-content", "frame-tested", "frame-title-unique", "frame-title", "heading-order",
    "hidden-content", "html-has-lang", "html-lang-valid", "html-xml-lang-mismatch",
    "identical-links-same-purpose", "image-alt", "image-redundant-alt", "input-button-name",
    "input-image-alt", "label-content-name-mismatch", "label-title-only", "label",
    "landmark-banner-is-top-level", "landmark-complementary-is-top-level",
    "landmark-contentinfo-is-top-level", "landmark-main-is-top-level",
    "landmark-no-duplicate-banner", "landmark-no-duplicate-contentinfo",
    "landmark-no-duplicate-main", "landmark-one-main", "landmark-unique", "link-in-text-block",
    "link-name", "list", "listitem", "marquee", "meta-refresh-no-exceptions", "meta-refresh",
    "meta-viewport-large", "meta-viewport", "nested-interactive", "no-autoplay-audio", "object-alt",
    "p-as-heading", "page-has-heading-one", "presentation-role-conflict", "region", "role-img-alt",
    "scope-attr-valid", "scrollable-region-focusable", "select-name", "server-side-image-map",
    "skip-link", "summary-name", "svg-img-alt", "tabindex", "table-duplicate-name",
    "table-fake-caption", "target-size", "td-has-header", "td-headers-attr", "th-has-data-cells",
    "valid-lang", "video-caption",
]

# rule id -> the fixture. `body` breaks the rule, `pass` satisfies it.
RULES: dict[str, dict] = {
    # ----- ARIA -------------------------------------------------------------------------------
    "accesskeys": {
        "body": '<div accesskey="B">first</div>\n<div accesskey="B">second</div>',
        "pass": '<div accesskey="B">first</div>\n<div accesskey="A">second</div>',
        "note": "two elements with the same accesskey",
    },
    "area-alt": {
        "body": '<map name="areas"><area href="#one" alt=""></map>',
        "pass": '<map name="areas"><area href="#one" alt="Bananas"></map>',
        "note": "an image-map area with an empty alt",
    },
    "aria-allowed-attr": {
        "body": '<div role="button" aria-checked="true">Press</div>',
        "pass": '<div role="button" aria-expanded="false">Press</div>',
        "note": "aria-checked on a button, which does not support it",
    },
    "aria-allowed-role": {
        "body": '<ol role="banner"><li>one</li></ol>',
        "pass": '<ol role="list"><li>one</li></ol>',
        "note": "role=banner on an ol",
    },
    "aria-braille-equivalent": {
        "body": '<button aria-braillelabel="hello"></button>',
        "pass": '<button aria-braillelabel="hello">Hello</button>',
        "expect": "incomplete",
        "note": "a braille label with no spoken equivalent",
    },
    "aria-command-name": {
        "body": '<div role="link"></div>',
        "pass": '<div role="link">Home</div>',
        "note": "a link role with no name",
    },
    "aria-conditional-attr": {
        "body": '<div role="table"><div role="row" aria-expanded="false">cell</div></div>',
        "pass": '<div role="table"><div role="row">cell</div></div>',
        "note": "aria-expanded on a row of a plain table",
    },
    "aria-deprecated-role": {
        "body": '<div role="doc-endnote">a note</div>',
        "pass": '<div role="note">a note</div>',
        "note": "the deprecated doc-endnote role",
    },
    "aria-dialog-name": {
        "body": '<div role="dialog">content</div>',
        "pass": '<div role="dialog" aria-label="Settings">content</div>',
        "note": "a dialog with no name",
    },
    "aria-hidden-body": {
        "body": "<p>text</p>",
        "opts": {"body_attrs": 'aria-hidden="true"'},
        "note": "aria-hidden on the body element",
    },
    "aria-hidden-focus": {
        "body": '<div aria-hidden="true"><button>Focus me</button></div>',
        "pass": '<div aria-hidden="true"><p>Text</p></div>',
        "note": "a focusable button inside aria-hidden",
    },
    "aria-input-field-name": {
        "body": '<div role="textbox"></div>',
        "pass": '<div role="textbox" aria-label="Search"></div>',
        "note": "a textbox role with no name",
    },
    "aria-meter-name": {
        "body": '<div role="meter" aria-valuenow="5" aria-valuemin="0" aria-valuemax="10"></div>',
        "pass": '<div role="meter" aria-label="Storage" aria-valuenow="5" aria-valuemin="0" '
                'aria-valuemax="10"></div>',
        "note": "a meter role with no name",
    },
    "aria-progressbar-name": {
        "body": '<div role="progressbar" aria-valuenow="5"></div>',
        "pass": '<div role="progressbar" aria-label="Loading" aria-valuenow="5"></div>',
        "note": "a progressbar role with no name",
    },
    "aria-prohibited-attr": {
        "body": '<div role="caption" aria-label="a label"></div>',
        "pass": '<div role="caption"></div>',
        "note": "aria-label on a role that prohibits naming",
    },
    "aria-required-attr": {
        "body": '<div role="checkbox"></div>',
        "pass": '<div role="checkbox" aria-checked="false"></div>',
        "note": "a checkbox role with no aria-checked",
    },
    "aria-required-children": {
        "body": '<div role="list"><div role="button">not a list item</div></div>',
        "pass": '<div role="list"><div role="listitem">item</div></div>',
        "note": "a list role with no listitem children",
    },
    "aria-required-parent": {
        "body": '<div role="listitem">item</div>',
        "pass": "<ul><li>item</li></ul>",
        "note": "a listitem role outside a list",
    },
    "aria-roledescription": {
        "body": '<div aria-roledescription="fancy">text</div>',
        "pass": '<div role="button" aria-roledescription="fancy">text</div>',
        "note": "a role description on an element with no role",
    },
    "aria-roles": {
        "body": '<div role="lol">text</div>',
        "pass": '<div role="button">text</div>',
        "note": "a role that does not exist",
    },
    "aria-tab-name": {
        "body": '<div role="tablist"><div role="tab"></div></div>',
        "pass": '<div role="tablist"><div role="tab" aria-label="First tab"></div></div>',
        "note": "a tab role with no name",
    },
    "aria-text": {
        "body": '<div role="text"><button>Press</button></div>',
        "pass": '<div role="text">plain text</div>',
        "note": "role=text with a focusable descendant",
    },
    "aria-toggle-field-name": {
        "body": '<div role="option"></div>',
        "pass": '<div role="option">Option one</div>',
        "note": "an option role with no name",
    },
    "aria-tooltip-name": {
        "body": '<div role="tooltip"></div>',
        "pass": '<div role="tooltip" aria-label="A hint"></div>',
        "note": "a tooltip role with no name",
    },
    "aria-treeitem-name": {
        "body": '<div role="tree"><div role="treeitem"></div></div>',
        "pass": '<div role="tree"><div role="treeitem">Item</div></div>',
        "note": "a treeitem role with no name",
    },
    "aria-valid-attr-value": {
        "body": '<div aria-hidden="maybe">text</div>',
        "pass": '<div aria-hidden="true">text</div>',
        "note": "aria-hidden with a value that is not a boolean",
    },
    "aria-valid-attr": {
        "body": '<div aria-notreal="x">text</div>',
        "pass": '<div aria-label="x">text</div>',
        "note": "an attribute that is not an ARIA attribute",
    },
    # ----- names and labels --------------------------------------------------------------------
    "audio-caption": {
        "body": '<audio src="tone.wav" controls></audio>',
        "pass": '<audio src="tone.wav" controls><track kind="captions" src="captions.vtt" srclang="en" '
                'label="English"></audio>',
        "expect": "incomplete",
        "note": "an audio element with no captions track (axe reports it as needing review)",
    },
    "autocomplete-valid": {
        "body": '<input type="text" autocomplete="colour">',
        "pass": '<input type="text" autocomplete="name">',
        "note": "an autocomplete token that is not valid for the field",
    },
    "avoid-inline-spacing": {
        "body": '<p style="line-height: 1.4 !important">A paragraph with enough words in it to '
                'wrap onto more than one line at the width of a phone screen.</p>',
        "pass": '<p style="line-height: 1.5">A paragraph with enough words in it to wrap onto more '
                'than one line at the width of a phone screen.</p>',
        "note": "line-height set to important in a style attribute",
    },
    "blink": {
        "body": "<blink>Blinking text</blink>",
        "pass": "<span>Steady text</span>",
        "note": "a blink element",
    },
    "button-name": {
        "body": "<button></button>",
        "pass": "<button>Press</button>",
        "note": "a button with no text",
    },
    "bypass": {
        "body": '<nav><ul><li><a href="/one">One</a></li><li><a href="/two">Two</a></li></ul></nav>'
                '<p>Text under a repeated navigation block.</p>',
        "opts": {"wrap": "none"},
        "expect": "incomplete",
        "note": "repeated navigation with no skip link, no heading and no landmark",
    },
    "color-contrast-enhanced": {
        "body": '<p style="color:#767676;background-color:#ffffff">Faint text</p>',
        "pass": '<p style="color:#595959;background-color:#ffffff">Faint text</p>',
        "note": "text at 4.54:1, below the AAA threshold of 7:1",
    },
    "color-contrast": {
        "body": '<p style="color:#aaaaaa;background-color:#ffffff">Faint text</p>',
        "pass": '<p style="color:#333333;background-color:#ffffff">Faint text</p>',
        "note": "text at 2.32:1, below the AA threshold of 4.5:1",
    },
    "css-orientation-lock": {
        "body": "<p>Text</p>",
        "opts": {"head": "<style>@media (orientation: portrait) { body { transform: rotate(90deg); } }"
                         "</style>"},
        "note": "a media query that rotates the content in portrait",
    },
    "definition-list": {
        "body": "<dl><p>Not a term</p></dl>",
        "pass": "<dl><dt>Term</dt><dd>Definition</dd></dl>",
        "note": "a paragraph inside a definition list",
    },
    "dlitem": {
        "body": "<dt>Orphan term</dt>",
        "pass": "<dl><dt>Term</dt><dd>Definition</dd></dl>",
        "note": "a term outside a definition list",
    },
    "document-title": {
        "body": "<p>Text</p>",
        "opts": {"title": ""},
        "note": "no title element",
    },
    "duplicate-id": {
        "body": '<p id="dup">first</p>\n<p id="dup">second</p>',
        "pass": '<p id="one">first</p>\n<p id="two">second</p>',
        "note": "two elements with the same id",
    },
    "duplicate-id-active": {
        "body": '<button id="dup">first</button>\n<button id="dup">second</button>',
        "pass": '<button id="one">first</button>\n<button id="two">second</button>',
        "note": "two focusable elements with the same id",
    },
    "duplicate-id-aria": {
        "body": '<p id="dup">first</p>\n<p id="dup">second</p>\n<span aria-labelledby="dup">label</span>',
        "pass": '<p id="one">first</p>\n<p id="two">second</p>\n<span aria-labelledby="one">label</span>',
        "expect": "incomplete",
        "note": "an aria-labelledby pointing at a repeated id",
    },
    "empty-heading": {
        "body": "<h2></h2>",
        "pass": "<h2>Section</h2>",
        "note": "a heading with no text",
    },
    "empty-table-header": {
        "body": "<table><caption>Data</caption><tr><th></th><td>1</td></tr></table>",
        "pass": "<table><caption>Data</caption><tr><th>Name</th><td>1</td></tr></table>",
        "note": "a table header cell with no text",
    },
    "focus-order-semantics": {
        "body": '<span tabindex="0">Not interactive</span>',
        "pass": '<div role="button" tabindex="0">Press</div>',
        "note": "a non-interactive element in the tab order",
    },
    "form-field-multiple-labels": {
        "body": '<input id="name" type="text">\n<label for="name">First label</label>\n'
                '<label for="name">Second label</label>',
        "pass": '<input id="name" type="text">\n<label for="name">First label</label>',
        "expect": "incomplete",
        "note": "two labels for one field",
    },
    "frame-focusable-content": {
        "body": '<iframe src="frame.html" title="Frame" tabindex="-1"></iframe>',
        "pass": '<iframe src="frame.html" title="Frame"></iframe>',
        "expect": "not-applicable",
        "note": "a frame with focusable content and tabindex=-1 (axe-core does not test the "
                "frame in this harness, so the rule does not apply to the page)",
    },
    "frame-tested": {
        "body": '<iframe src="frame.html" title="Frame"></iframe>',
        "pass": None,
        "expect": "incomplete",
        "note": "a frame axe-core cannot test (axe reports it as needing review)",
    },
    "frame-title-unique": {
        "body": '<iframe src="frame.html" title="Same"></iframe>\n'
                '<iframe src="frame.html" title="Same"></iframe>',
        "pass": '<iframe src="frame.html" title="First"></iframe>\n'
                '<iframe src="frame.html" title="Second"></iframe>',
        "expect": "incomplete",
        "note": "two frames with the same title",
    },
    "frame-title": {
        "body": '<iframe src="frame.html"></iframe>',
        "pass": '<iframe src="frame.html" title="Frame"></iframe>',
        "note": "a frame with no title",
    },
    "heading-order": {
        "body": "<h3>Skipped a level</h3>",
        "pass": "<h2>A level down</h2>",
        "note": "a heading that skips a level",
    },
    "hidden-content": {
        "body": '<p style="display:none">Hidden text</p>',
        "pass": "<p>Visible text</p>",
        "expect": "incomplete",
        "note": "content hidden with display:none (axe reports it as needing review)",
    },
    "html-has-lang": {
        "body": "<p>Text</p>",
        "opts": {"html_attrs": ""},
        "note": "no lang attribute on html",
    },
    "html-lang-valid": {
        "body": "<p>Text</p>",
        "opts": {"html_attrs": 'lang="english"'},
        "note": "a lang attribute that is not a language tag",
    },
    "html-xml-lang-mismatch": {
        "body": "<p>Text</p>",
        "opts": {"html_attrs": 'lang="en" xml:lang="fr"'},
        "note": "lang and xml:lang that disagree",
    },
    "identical-links-same-purpose": {
        "body": '<p><a href="/one">Read more</a> and <a href="/two">Read more</a></p>',
        "pass": '<p><a href="/one">Read more</a> and <a href="/two">Read the other page</a></p>',
        "expect": "incomplete",
        "note": "two links with the same name and different destinations",
    },
    "image-alt": {
        "body": '<img src="picture.png">',
        "pass": '<img src="picture.png" alt="A picture">',
        "note": "an image with no alt",
    },
    "image-redundant-alt": {
        "body": '<p><img src="picture.png" alt="Bananas">Bananas</p>',
        "pass": '<p><img src="picture.png" alt="A bunch of fruit">Bananas</p>',
        "note": "the alt text repeats the text next to the image",
    },
    "input-button-name": {
        "body": '<input type="button">',
        "pass": '<input type="button" value="Send">',
        "note": "a submit input with no value",
    },
    "input-image-alt": {
        "body": '<input type="image" src="button.png">',
        "pass": '<input type="image" src="button.png" alt="Send">',
        "note": "an image button with no alt",
    },
    "label-content-name-mismatch": {
        "body": '<button aria-label="Find">Search</button>',
        "pass": '<button>Search</button>',
        "note": "a visible label whose text is not in the accessible name",
    },
    "label-title-only": {
        "body": '<input id="q" type="text" title="Search">',
        "pass": '<label for="q">Search</label>\n<input id="q" type="text">',
        "note": "a field labelled only by its title",
    },
    "label": {
        "body": '<input type="text">',
        "pass": '<label for="q">Search</label>\n<input id="q" type="text">',
        "note": "a field with no label",
    },
    "landmark-banner-is-top-level": {
        "body": '<div role="banner">Banner</div>',
        "pass": '<div role="banner">Banner</div>',
        "pass_opts": {"wrap": "body"},
        "note": "a banner landmark inside the main landmark",
    },
    "landmark-complementary-is-top-level": {
        "body": '<nav aria-label="Menu"><div role="complementary">Aside</div></nav>',
        "pass": '<div role="complementary">Aside</div>',
        "pass_opts": {"wrap": "body"},
        "note": "a complementary landmark inside another landmark",
    },
    "landmark-contentinfo-is-top-level": {
        "body": '<div role="contentinfo">Footer</div>',
        "pass": '<div role="contentinfo">Footer</div>',
        "pass_opts": {"wrap": "body"},
        "note": "a contentinfo landmark inside the main landmark",
    },
    "landmark-main-is-top-level": {
        "body": '<div role="main">A second main</div>',
        "pass": "<p>No second main landmark here.</p>",
        "note": "a main landmark inside the main landmark",
    },
    "landmark-no-duplicate-banner": {
        "body": '<div role="banner">First banner</div>\n<div role="banner">Second banner</div>',
        "pass": '<div role="banner">The only banner</div>',
        "opts": {"wrap": "body"},
        "pass_opts": {"wrap": "body"},
        "note": "two banner landmarks",
    },
    "landmark-no-duplicate-contentinfo": {
        "body": '<div role="contentinfo">First footer</div>\n<div role="contentinfo">Second footer</div>',
        "pass": '<div role="contentinfo">The only footer</div>',
        "opts": {"wrap": "body"},
        "pass_opts": {"wrap": "body"},
        "note": "two contentinfo landmarks",
    },
    "landmark-no-duplicate-main": {
        "body": "<main>First main</main>\n<main>Second main</main>",
        "pass": "<main>The only main</main>",
        "opts": {"wrap": "body"},
        "pass_opts": {"wrap": "body"},
        "note": "two main landmarks",
    },
    "landmark-one-main": {
        "body": "<p>Text</p>",
        "opts": {"wrap": "none"},
        "note": "no main landmark",
    },
    "landmark-unique": {
        "body": '<nav aria-label="Menu">First</nav>\n<nav aria-label="Menu">Second</nav>',
        "pass": '<nav aria-label="Main menu">First</nav>\n<nav aria-label="Footer menu">Second</nav>',
        "opts": {"wrap": "body"},
        "pass_opts": {"wrap": "body"},
        "note": "two navigation landmarks with the same name",
    },
    "link-in-text-block": {
        "body": '<p style="color:#333333">Read the <a href="#" style="color:#333333;'
                'background-color:#eeeeee;text-decoration:none">documentation</a> for more.</p>',
        "pass": '<p style="color:#333333">Read the <a href="#" style="color:#0000ee">documentation</a> '
                "for more.</p>",
        "note": "a link in a text block that is only told apart by colour",
    },
    "link-name": {
        "body": '<a href="#"></a>',
        "pass": '<a href="#">A link</a>',
        "note": "a link with no text",
    },
    "list": {
        "body": "<ul><div>Not a list item</div></ul>",
        "pass": "<ul><li>An item</li></ul>",
        "note": "a div inside a list",
    },
    "listitem": {
        "body": "<li>An orphan item</li>",
        "pass": "<ul><li>An item</li></ul>",
        "note": "a list item outside a list",
    },
    "marquee": {
        "body": "<marquee>Scrolling text</marquee>",
        "pass": "<p>Steady text</p>",
        "note": "a marquee element",
    },
    "meta-refresh": {
        "body": "<p>Text</p>",
        "opts": {"head": '<meta http-equiv="refresh" content="30">'},
        "note": "a refresh after 30 seconds",
    },
    "meta-refresh-no-exceptions": {
        "body": "<p>Text</p>",
        "opts": {"head": '<meta http-equiv="refresh" content="86400">'},
        "note": "a refresh after a day",
    },
    "meta-viewport": {
        "body": "<p>Text</p>",
        "opts": {"head": '<meta name="viewport" content="user-scalable=no">'},
        "note": "a viewport meta that stops the user from zooming",
    },
    "meta-viewport-large": {
        "body": "<p>Text</p>",
        "opts": {"head": '<meta name="viewport" content="maximum-scale=4">'},
        "note": "a viewport meta that caps the zoom below 500%",
    },
    "nested-interactive": {
        "body": '<button>Press <a href="#">a link</a></button>',
        "pass": '<button>Press</button>\n<a href="#">a link</a>',
        "note": "a link inside a button",
    },
    "no-autoplay-audio": {
        "body": '<audio src="tone.wav" autoplay loop></audio>',
        "pass": '<audio src="tone.wav" autoplay loop controls></audio>',
        "expect": "incomplete",
        "note": "an audio element that plays itself with no way to stop it",
    },
    "object-alt": {
        "body": '<object data="frame.html"></object>',
        "pass": '<object data="frame.html" aria-label="An embedded page"></object>',
        "note": "an object with no name",
    },
    "p-as-heading": {
        "body": '<p style="font-weight:bold;font-size:1.5em">Title</p>\n'
                "<p>An ordinary paragraph with rather more words in it than the line above.</p>",
        "pass": "<p>An ordinary paragraph with rather more words in it than the line above.</p>\n"
                "<p>Another ordinary paragraph with rather more words in it as well.</p>",
        "note": "a paragraph styled like a heading (axe reports it as needing review)",
    },
    "page-has-heading-one": {
        "body": "<p>Text without a heading</p>",
        "opts": {"wrap": "none"},
        "note": "no level one heading",
    },
    "presentation-role-conflict": {
        "body": '<img src="picture.png" alt="" role="presentation" tabindex="0">',
        "pass": '<img src="picture.png" alt="" role="presentation">',
        "note": "a presentational element that is still in the tab order",
    },
    "region": {
        "body": "<p>Text outside any landmark</p>",
        "opts": {"wrap": "none"},
        "note": "content outside every landmark",
    },
    "role-img-alt": {
        "body": '<div role="img"></div>',
        "pass": '<div role="img" aria-label="A picture"></div>',
        "note": "an image role with no name",
    },
    "scope-attr-valid": {
        "body": '<table><tr><th scope="whatever">Header</th></tr></table>',
        "pass": '<table><tr><th scope="col">Header</th></tr></table>',
        "note": "a scope value that is not row, rowgroup, col or colgroup",
    },
    "scrollable-region-focusable": {
        "body": '<div style="overflow:auto;width:120px;height:40px"><p>Some text in a small box that '
                "scrolls.</p></div>",
        "pass": '<div style="overflow:auto;width:120px;height:40px" tabindex="0"><p>Some text in a small '
                "box that scrolls.</p></div>",
        "note": "a scrollable box that cannot be reached with the keyboard",
    },
    "select-name": {
        "body": "<select><option>One</option></select>",
        "pass": '<label for="s">Pick one</label>\n<select id="s"><option>One</option></select>',
        "note": "a select with no name",
    },
    "server-side-image-map": {
        "body": '<img src="picture.png" ismap>',
        "pass": '<img src="picture.png">',
        "expect": "incomplete",
        "note": "a server-side image map",
    },
    "skip-link": {
        "body": '<a href="#missing" style="position:absolute;left:-10000px;top:auto">'
                "Skip to the content</a>",
        "pass": '<a href="#main" style="position:absolute;left:-10000px;top:auto">'
                "Skip to the content</a>",
        "pass_opts": {"main_id": "main", "main_attrs": ' tabindex="-1"'},
        "note": "a skip link whose target does not exist",
    },
    "summary-name": {
        "body": "<details><summary></summary>Details</details>",
        "pass": "<details><summary>More</summary>Details</details>",
        "note": "a summary element with no text",
    },
    "svg-img-alt": {
        "body": '<svg role="img" width="20" height="20"></svg>',
        "pass": '<svg role="img" aria-label="A chart" width="20" height="20"></svg>',
        "note": "an svg with the image role and no name",
    },
    "tabindex": {
        "body": '<div tabindex="1">Text</div>',
        "pass": '<div tabindex="0">Text</div>',
        "note": "a positive tabindex",
    },
    "table-duplicate-name": {
        "body": '<table summary="Quarterly report"><caption>Quarterly report</caption>'
                "<tr><td>1</td></tr></table>",
        "pass": '<table summary="Figures"><caption>Quarterly report</caption><tr><td>1</td></tr></table>',
        "note": "a caption that repeats the summary attribute",
    },
    "table-fake-caption": {
        "body": '<table><tr><td colspan="5"><strong>Sales</strong></td></tr>'
                "<tr><td>Q1</td><td>10</td><td>12</td><td>14</td><td>16</td></tr>"
                "<tr><td>Q2</td><td>20</td><td>22</td><td>24</td><td>26</td></tr></table>",
        "pass": '<table><caption>Sales</caption><tr><td>Q1</td><td>10</td><td>12</td><td>14</td>'
                "<td>16</td></tr></table>",
        "note": "a first row used as a caption",
    },
    "target-size": {
        "body": '<button style="width:12px;height:12px;padding:0;font-size:6px;line-height:12px">x</button>'
                '<button style="width:12px;height:12px;padding:0;font-size:6px;line-height:12px">y</button>',
        "pass": '<button style="width:40px;height:40px">Press</button>',
        "note": "a touch target of 12 by 12 pixels",
    },
    "td-has-header": {
        "body": "<table><tr><th>Name</th><td>One</td><td>Two</td><td>Three</td></tr>"
                "<tr><td>Four</td><td>Five</td><td>Six</td><td>Seven</td></tr>"
                "<tr><td>Eight</td><td>Nine</td><td>Ten</td><td>Eleven</td></tr>"
                "<tr><td>Twelve</td><td>Thirteen</td><td>Fourteen</td><td>Fifteen</td></tr></table>",
        "pass": "<table><tr><th>Name</th><th>Size</th><th>Colour</th><th>Shape</th></tr>"
                "<tr><th>One</th><td>Two</td><td>Three</td><td>Four</td></tr>"
                "<tr><th>One</th><td>Two</td><td>Three</td><td>Four</td></tr>"
                "<tr><th>One</th><td>Two</td><td>Three</td><td>Four</td></tr></table>",
        "note": "a data cell in a four by four table with no header",
    },
    "td-headers-attr": {
        "body": '<table><tr><th id="head">Header</th><td headers="nowhere">1</td></tr></table>',
        "pass": '<table><tr><th id="head">Header</th><td headers="head">1</td></tr></table>',
        "note": "a headers attribute pointing at an id that is not in the table",
    },
    "th-has-data-cells": {
        "body": '<table><tr><th>Name</th><td>A value</td></tr>'
                '<tr><th colspan="2">A summary row</th></tr></table>',
        "pass": '<table><tr><th>Name</th><td>A value</td></tr>'
                '<tr><th>Other</th><td>Another value</td></tr></table>',
        "expect": "incomplete",
        "note": "a header cell with no data cells under it",
    },
    "valid-lang": {
        "body": '<p lang="gibberish-US">Text</p>',
        "pass": '<p lang="en">Text</p>',
        "note": "a lang attribute that is not a language tag",
    },
    "video-caption": {
        "body": '<video src="tone.wav" controls></video>',
        "pass": '<video src="tone.wav" controls><track kind="captions" src="captions.vtt" srclang="en" '
                'label="English"></video>',
        "expect": "incomplete",
        "note": "a video element with no captions track (axe reports it as needing review)",
    },
}


def page(body: str, opts: dict | None = None) -> str:
    """One fixture page: the template with the fragment inside it."""
    opts = opts or {}
    doctype = "" if opts.get("doctype") is False else "<!DOCTYPE html>"
    html_attrs = opts.get("html_attrs", 'lang="en"')
    open_tag = f"<html {html_attrs}>" if html_attrs else "<html>"
    title = opts.get("title", "axe bench")
    title_markup = f"<title>{title}</title>" if title else ""
    head = opts.get("head", "")
    main_id = opts.get("main_id", "")
    main_attr = f' id="{main_id}"' if main_id else ""
    main_attr += opts.get("main_attrs", "")
    wrap = opts.get("wrap", "main")
    if wrap == "main":
        inner = f'<main{main_attr}>\n<h1>axe bench</h1>\n{body}\n</main>'
    elif wrap == "body":
        inner = body
    else:
        inner = body
    body_attrs = opts.get("body_attrs", "")
    body_open = f"<body {body_attrs}>" if body_attrs else "<body>"
    return (f"{doctype}\n{open_tag}\n<head>\n<meta charset=\"utf-8\">\n{title_markup}\n{head}\n</head>\n"
            f"{body_open}\n{inner}\n</body>\n</html>\n")


def wav(seconds: float = 4.0, rate: int = 8000) -> bytes:
    """A silent mono PCM wave file: the media element the autoplay rule needs to load."""
    frames = int(seconds * rate)
    data = bytes(frames)  # 8-bit unsigned, silence
    header = b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " + struct.pack(
        "<IHHIIHH", 16, 1, 1, rate, rate, 1, 8) + b"data" + struct.pack("<I", len(data))
    return header + data


def generate(root: Path) -> dict:
    """Write the fixtures under `root` and return the ground truth."""
    root = Path(root)
    root.mkdir(parents=True, exist_ok=True)
    rules: dict[str, dict] = {}
    for rule_id in EXPECTED_RULES:
        spec = RULES.get(rule_id)
        if spec is None:
            raise KeyError(f"no fixture for the rule {rule_id}")
        opts = spec.get("opts", {})
        break_dir = root / rule_id
        break_dir.mkdir(parents=True, exist_ok=True)
        (break_dir / "index.html").write_text(page(spec["body"], opts), encoding="utf-8")
        # Every rule gets a passing page: the fragment that satisfies it on the clean template.
        pass_body = spec.get("pass")
        pass_opts = spec.get("pass_opts", {})
        pass_dir = root / f"{rule_id}-pass"
        pass_dir.mkdir(parents=True, exist_ok=True)
        (pass_dir / "index.html").write_text(page(pass_body or "", pass_opts), encoding="utf-8")
        # The frames and the media the fixtures reference.
        if rule_id.startswith("frame-") or rule_id == "object-alt":
            (break_dir / "frame.html").write_text(
                '<!DOCTYPE html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n<title>frame</title>\n'
                "</head>\n<body>\n<p>Inside the frame</p>\n<a href=\"/elsewhere\">a link</a>\n</body>\n</html>\n",
                encoding="utf-8")
            if pass_dir is not None:
                (pass_dir / "frame.html").write_text(
                    (break_dir / "frame.html").read_text(encoding="utf-8"), encoding="utf-8")
        if rule_id in ("no-autoplay-audio", "audio-caption", "video-caption"):
            for directory in (break_dir, pass_dir):
                (directory / "tone.wav").write_bytes(wav())
        rules[rule_id] = {
            "rule": rule_id,
            "fixture": rule_id,
            "pass_fixture": f"{rule_id}-pass",
            "expected": spec.get("expect", "violation"),
            "note": spec.get("note", ""),
        }
    sites = {name: {"rule": name, "kind": "violation"} for name in rules}
    for rule_id, info in rules.items():
        sites[info["pass_fixture"]] = {"rule": rule_id, "kind": "pass"}
    truth = {
        "axe_version": "4.14.0",
        "rule_count": len(rules),
        "rules": rules,
        "sites": sites,
    }
    (root / "ground_truth.json").write_text(json.dumps(truth, indent=1, sort_keys=True) + "\n",
                                             encoding="utf-8")
    return truth


if __name__ == "__main__":
    here = Path(__file__).resolve().parent
    truth = generate(here / "fixtures")
    print(f"wrote {len(truth['sites'])} fixture pages for {truth['rule_count']} rules to "
          f"{here / 'fixtures'}")
