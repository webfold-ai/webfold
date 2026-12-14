//! The axe-backed accessibility audits: one fn per Lighthouse audit id, from the macro below.
//! The shared logic is in `axe_rule.rs`. Titles and descriptions are this crate's own wording.

use super::axe_rule::audit;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// Declares one `pub fn` per audit. Each takes the audit id, its score mode, title and description.
macro_rules! axe_audits {
    ($($name:ident, $id:literal, $mode:ident, $title:literal, $description:literal;)*) => {
        $(
            pub fn $name(cx: &AuditCx<'_>) -> AuditResult {
                audit(cx, $id, ScoreDisplayMode::$mode, $title, $description)
            }
        )*
    };
}

axe_audits! {
    accesskeys, "accesskeys", Binary, "Keyboard shortcuts are unique", "Each access key names one control only, so a shortcut never lands on the wrong element for a keyboard or switch user.";
    aria_allowed_attr, "aria-allowed-attr", Binary, "ARIA attributes suit their role", "Each ARIA attribute on an element is one its role allows, so assistive technology does not receive contradictory meaning.";
    aria_allowed_role, "aria-allowed-role", Informative, "Roles suit their element", "A role is only given to an element that may carry it, so the element's meaning is not overridden in a confusing way.";
    aria_command_name, "aria-command-name", Binary, "Command controls have names", "Buttons and links acting as commands have a name, so a screen reader can say what activating them does.";
    aria_conditional_attr, "aria-conditional-attr", Binary, "Conditional ARIA attributes match their state", "Attributes that only apply in certain states, such as checked on a checkbox role, are used with the matching state.";
    aria_deprecated_role, "aria-deprecated-role", Binary, "No withdrawn ARIA roles", "Roles removed from the ARIA specification are replaced, so every assistive technology reads the element the same way.";
    aria_dialog_name, "aria-dialog-name", Binary, "Dialogs have names", "Each dialog has a name, so a screen reader announces what the dialog is when it opens.";
    aria_hidden_body, "aria-hidden-body", Binary, "The page body is not hidden", "aria-hidden is not set on the body, which would hide the whole page from screen readers.";
    aria_hidden_focus, "aria-hidden-focus", Binary, "Hidden content holds no focus stops", "Content hidden with aria-hidden contains no focusable controls, so keyboard focus never lands on something a screen reader skips.";
    aria_input_field_name, "aria-input-field-name", Binary, "Text fields have names", "Text boxes, search boxes and comboboxes have an accessible name that says what to type.";
    aria_meter_name, "aria-meter-name", Binary, "Meters have names", "Each meter has a name that says what quantity it shows.";
    aria_progressbar_name, "aria-progressbar-name", Binary, "Progress bars have names", "Each progress bar has a name that says what is progressing.";
    aria_prohibited_attr, "aria-prohibited-attr", Binary, "No names where a role forbids them", "Roles that prohibit a naming attribute do not carry one, because the name would be ignored or misread.";
    aria_required_attr, "aria-required-attr", Binary, "Required ARIA states are present", "Roles such as checkbox or slider come with the states they need, so the control's state can be read aloud.";
    aria_required_children, "aria-required-children", Binary, "Composite roles have their children", "Roles such as list or tree need the child roles they depend on, so the structure is announced in full.";
    aria_required_parent, "aria-required-parent", Binary, "Child roles sit inside their parent", "A role such as listitem sits inside the parent role it needs, so the structure is complete for assistive technology.";
    aria_roles, "aria-roles", Binary, "ARIA roles are real roles", "Every role value is a current, non-abstract ARIA role, so the element's meaning is known.";
    aria_text, "aria-text", Binary, "The text role is used correctly", "The text role is not put on content a user can focus or act on.";
    aria_toggle_field_name, "aria-toggle-field-name", Binary, "Toggles have names", "Checkboxes, radio buttons and switches have a name, so the choice they offer is announced.";
    aria_tooltip_name, "aria-tooltip-name", Binary, "Tooltips have names", "Each tooltip has text that a screen reader announces with the control it describes.";
    aria_treeitem_name, "aria-treeitem-name", Binary, "Tree items have names", "Each tree item has a name, so a tree can be navigated and announced.";
    aria_valid_attr_value, "aria-valid-attr-value", Binary, "ARIA attribute values are valid", "ARIA attributes take values of the right kind, such as true or false, or the id of an element that exists.";
    aria_valid_attr, "aria-valid-attr", Binary, "ARIA attribute names are valid", "Every aria-* attribute name is one the specification defines, so a typo does not silently do nothing.";
    button_name, "button-name", Binary, "Buttons have names", "Every button has text or a label, so its purpose is announced.";
    bypass, "bypass", Informative, "Repeated blocks can be skipped", "The page offers a skip link or a landmark, so keyboard users can jump past navigation repeated on every page.";
    color_contrast, "color-contrast", Binary, "Text has enough contrast", "Text contrasts with its background enough to be read by people with low vision or colour blindness.";
    definition_list, "definition-list", Binary, "Definition lists are well formed", "A definition list holds only term and definition groups, so each term is paired with its definition when announced.";
    dlitem, "dlitem", Binary, "Definition terms sit in a list", "A term or definition element belongs to a definition list, so its relationship is announced.";
    document_title, "document-title", Binary, "The page has a title", "The document has a title, so a user can tell tabs and windows apart.";
    duplicate_id_aria, "duplicate-id-aria", Informative, "IDs that ARIA uses are unique", "An id that an ARIA reference points to appears once, so the reference reaches the element it means.";
    empty_heading, "empty-heading", Informative, "Headings have text", "A heading has text, since an empty heading is announced as a blank section.";
    form_field_multiple_labels, "form-field-multiple-labels", Informative, "Form fields have one label", "A form field has one label, since several labels give a confusing name.";
    frame_title, "frame-title", Binary, "Frames have titles", "Each frame has a title that says what it contains.";
    heading_order, "heading-order", Binary, "Headings follow a sequence", "Heading levels do not skip, so the outline a screen reader user navigates by makes sense.";
    html_has_lang, "html-has-lang", Binary, "The page declares its language", "The html element has a lang attribute, so a screen reader uses the right pronunciation.";
    html_lang_valid, "html-lang-valid", Binary, "The page language is valid", "The lang value is a real language tag, so the right voice is chosen.";
    html_xml_lang_mismatch, "html-xml-lang-mismatch", Binary, "Language attributes agree", "When both lang and xml:lang are set on the html element they name the same language.";
    identical_links_same_purpose, "identical-links-same-purpose", Informative, "Links with the same name go to the same place", "Links that share a name point to the same destination, so a user is not surprised by where they land.";
    image_alt, "image-alt", Binary, "Images have text alternatives", "Each image that carries content has alt text, so a screen reader user gets the same information.";
    image_redundant_alt, "image-redundant-alt", Informative, "Alt text is not repeated", "Alt text does not repeat the words next to the image, so a screen reader does not read the same thing twice.";
    input_button_name, "input-button-name", Binary, "Input buttons have names", "Submit, reset and button inputs have a value or name that says what they do.";
    input_image_alt, "input-image-alt", Binary, "Image buttons have alt text", "An image used as a button has alt text describing the action.";
    label_content_name_mismatch, "label-content-name-mismatch", Binary, "Visible labels are part of the name", "The visible text of a control is contained in its accessible name, so a speech user can say what they see.";
    label, "label", Binary, "Form fields have labels", "Each form field has a label, so the user knows what to enter.";
    landmark_one_main, "landmark-one-main", Binary, "The page has one main region", "The page has a main landmark, so a screen reader user can jump straight to the content.";
    link_name, "link-name", Binary, "Links have names", "Each link has text that says where it goes, so a screen reader can announce it.";
    link_in_text_block, "link-in-text-block", Binary, "Links in running text stand out", "A link inside a block of text is marked by more than colour, so it is visible to people who cannot tell colours apart.";
    list, "list", Binary, "Lists hold only list items", "A list contains only list items, so its items are counted and announced correctly.";
    listitem, "listitem", Binary, "List items sit in a list", "A list item belongs to a list, so its place in the structure is announced.";
    meta_refresh, "meta-refresh", Binary, "No timed page refresh", "The page does not refresh or redirect after a delay, which moves people without warning.";
    meta_viewport, "meta-viewport", Binary, "Pinch zoom is allowed", "The viewport settings do not block zooming, so people with low vision can enlarge the page.";
    object_alt, "object-alt", Binary, "Embedded objects have alternatives", "Each embedded object has a text alternative, so its content is available without sight.";
    select_name, "select-name", Binary, "Select menus have names", "Each select menu has a label, so the user knows what the choice is.";
    skip_link, "skip-link", Binary, "Skip links reach a real target", "A skip link points at a target that exists and can take focus.";
    tabindex, "tabindex", Binary, "No positive tabindex values", "No element sets a tabindex above zero, which would override the natural order that keyboard users rely on.";
    table_duplicate_name, "table-duplicate-name", Informative, "Table captions differ from summaries", "A table's caption and summary do not repeat the same text.";
    table_fake_caption, "table-fake-caption", Binary, "Tables use real captions", "A table does not use a row or cell in place of a caption, so the caption is announced as one.";
    target_size, "target-size", Binary, "Touch targets are large enough", "Interactive targets are big enough to hit, so people with limited dexterity can use them.";
    td_has_header, "td-has-header", Binary, "Large data tables have headers", "A large data table has header cells, so each value is announced with its heading.";
    td_headers_attr, "td-headers-attr", Binary, "Header references point at headers", "A headers attribute names header cells that exist in the same table.";
    th_has_data_cells, "th-has-data-cells", Informative, "Header cells label data", "Each header cell labels data cells, so the header is announced with the values it describes.";
    valid_lang, "valid-lang", Binary, "Language values are valid", "A lang attribute on any element is a valid language tag.";
    video_caption, "video-caption", Informative, "Videos have captions", "A video with sound has a captions track, so a deaf user can follow it.";
    autocomplete_valid, "autocomplete-valid", Binary, "Autofill tokens are valid", "Autocomplete values on form fields are ones the specification defines, so browsers can offer the right fill-in.";
    presentation_role_conflict, "presentation-role-conflict", Binary, "Presentation role does not conflict", "An element given no role is not also focusable or named, since the two contradict each other.";
    svg_img_alt, "svg-img-alt", Binary, "SVG images have names", "An SVG with role img has a name, so its meaning is announced.";
}
