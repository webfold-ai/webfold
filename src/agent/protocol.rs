//! agent protocol — the wire schema of the native agent browser.
//!
//! One schema, three transports: in-process Rust calls (`crate::agent::AgentBrowser`), the
//! line-delimited JSON stdio loop in `src/bin/agent_browser.rs`, and the loopback TCP listener in
//! that same binary. Nothing here runs JavaScript. A handle is an opaque FNV-1a digest of
//! `(session_id, revision, node_index, kind)` — stable only within one observation, which is
//! exactly what makes staleness checkable rather than a promise.
//!
//! Two rules the schema encodes instead of leaving to prose:
//!
//! 1. **Geometry is optional and never invented.** `OfferedAction::geometry` is `None` when
//!    `layout::layout_page_with_geometry` produced no rect for that element (see that function's
//!    doc comment for which elements get one). A missing rect is reported as missing.
//! 2. **Unknown capability is an error, not a silent drop.** Every rejection path has a
//!    [`ActError`] variant with a machine-readable `code`, and every rejected act returns that
//!    error instead of a successful-looking observation.

use serde::{Deserialize, Serialize};

/// Backend name reported in [`BackendIdentity::name`]. The identity of *what answered*, not what
/// the caller hoped for — a viewer can assert on it.
pub const BACKEND_NAME: &str = "webfold-native";

/// Backend kind: a real DOM implemented in Rust. There is no JS runtime behind this value and
/// the field is serialized as `false` on [`BackendIdentity::javascript_runtime`] so a consumer
/// never has to guess.
pub const BACKEND_KIND: &str = "rust-dom";

/// What this backend genuinely cannot do, reported verbatim in
/// [`Capabilities::unsupported_note`] rather than being left for the caller to discover.
pub const UNSUPPORTED_NOTE: &str =
    "no JavaScript execution and no injected script: behavior driven \
only by a JS handler (fetch-on-click, client-side routing, dynamic framework mount) is not \
observed or executed; unsupported actions are rejected with code=unsupported, never emulated";

/// Maximum bytes of page text carried in one observation (the flag `text_truncated` says it hit).
pub const MAX_TEXT_BYTES: usize = 16 * 1024;

/// Maximum offered actions in one observation; the observation reports `actions_truncated`.
pub const MAX_ACTIONS: usize = 512;

/// Which backend answered. Present in every observation so a remote viewer can render the
/// identity instead of trusting a label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendIdentity {
    pub name: String,
    pub kind: String,
    pub version: String,
    /// Process id of the backend, so an operator can verify which process a run actually used.
    pub pid: u32,
    /// Always false for this backend. Serialized explicitly so absence is never ambiguous.
    pub javascript_runtime: bool,
    /// The real type behind the observation.
    pub dom_source: String,
}

impl Default for BackendIdentity {
    fn default() -> Self {
        Self {
            name: BACKEND_NAME.to_string(),
            kind: BACKEND_KIND.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            javascript_runtime: false,
            dom_source: "webfold::dom::Document".to_string(),
        }
    }
}

/// The typed operations an agent may choose from. One enum, one spelling, on the wire and in
/// Rust — a caller never sends a free-form verb string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionKind {
    /// Activate a control: follow a link, toggle a checkbox/radio, press a button, submit a form.
    Click,
    /// Replace the value of a text input or textarea.
    Fill,
    /// Choose an `<option>` of a `<select>` by value (falling back to its label text).
    Select,
    /// Press a key against a focusable target: `Tab`, `Enter`, `Escape`, `ArrowDown`, `ArrowUp`.
    Key,
    /// Scroll the page by a delta in CSS pixels.
    Scroll,
}

impl ActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ActionKind::Click => "click",
            ActionKind::Fill => "fill",
            ActionKind::Select => "select",
            ActionKind::Key => "key",
            ActionKind::Scroll => "scroll",
        }
    }
}

impl std::fmt::Display for ActionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Per-element state an agent needs before choosing (and the backend re-checks before acting).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElementState {
    pub disabled: bool,
    /// `checkbox`/`radio` only; `None` for every other element (unknown, not "unchecked").
    pub checked: Option<bool>,
    /// The currently chosen `<option>` value of a `<select>`; `None` outside a `<select>`.
    pub selected: Option<String>,
    pub focused: bool,
    pub required: bool,
    pub readonly: bool,
}

impl Default for ElementState {
    fn default() -> Self {
        Self {
            disabled: false,
            checked: None,
            selected: None,
            focused: false,
            required: false,
            readonly: false,
        }
    }
}

/// A real rendered rectangle in document coordinates. `OfferedAction::geometry` is `None` rather
/// than a zero rect when layout produced no rect for the element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// One thing the agent may do, right now, to this document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferedAction {
    /// Opaque, single-observation-scoped. `None` action kind is not expressible: every entry
    /// carries exactly one kind, because a handle *is* (session, revision, node, kind).
    pub handle: String,
    pub kind: ActionKind,
    /// Effective ARIA role from `a11y::effective_role` (explicit valid `role=` else implicit).
    pub role: String,
    /// Accessible name from `a11y::accessible_name`, falling back to visible text, then
    /// `value`/`name`/`id` — the fallback order is reported so a consumer can tell which it got.
    pub label: String,
    pub value: Option<String>,
    pub state: ElementState,
    /// Document-space rect from the layout pass. `None` = layout produced no rect (not invented).
    pub geometry: Option<Rect>,
    /// `geometry.y - scroll_y`, i.e. where it sits relative to the viewport right now.
    pub viewport_y: Option<i64>,
    /// `href` for a link, the resolved form `action` for a submit control.
    pub href: Option<String>,
    /// Whether `kind: key` is accepted on this handle (real `a11y::is_focusable`). A non-focusable
    /// target rejects `key` with `unsupported` instead of silently doing nothing.
    pub focusable: bool,
    /// Human-readable locator from `a11y::describe_selector` (CSS-ish, for logs/debug only —
    /// never an input to `act`).
    pub description: String,
}

/// What this backend can actually do. Explicit booleans + one honest note beat an enum the
/// caller has to guess the meaning of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub click: bool,
    pub fill: bool,
    pub select: bool,
    pub key: bool,
    pub scroll: bool,
    /// True when the layout pass ran and geometry is real for at least some elements.
    pub geometry: bool,
    /// Always false. Present so a consumer can assert it rather than infer it.
    pub javascript: bool,
    pub unsupported_note: String,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            click: true,
            fill: true,
            select: true,
            key: true,
            scroll: true,
            geometry: true,
            javascript: false,
            unsupported_note: UNSUPPORTED_NOTE.to_string(),
        }
    }
}

/// A point-in-time view of the document plus the typed actions available against it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub backend: BackendIdentity,
    pub session_id: String,
    pub page_id: u64,
    /// Monotonic per session. Every successful act increments it, which invalidates every
    /// previously issued handle — that is the staleness check, not a heuristic.
    pub revision: u64,
    pub url: String,
    pub title: String,
    pub text: String,
    pub text_truncated: bool,
    pub actions: Vec<OfferedAction>,
    pub actions_truncated: bool,
    pub capabilities: Capabilities,
    pub scroll_y: i64,
    pub document_height: i64,
    /// Handle of the focused element, if any.
    pub focused_handle: Option<String>,
    /// HTTP status of the navigation that produced this document (0 = never navigated, e.g. a
    /// locally loaded document).
    pub status: u16,
}

/// Payload for a typed action. Only the field the kind needs is read; the others must be absent,
/// otherwise the request is rejected as `invalid_payload` rather than partly honored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionPayload {
    /// `fill` — the new value.
    pub text: Option<String>,
    /// `key` — the key name (`Tab`, `Enter`, `Escape`, `ArrowDown`, `ArrowUp`).
    pub key: Option<String>,
    /// `scroll` — signed pixel delta.
    pub delta: Option<i64>,
    /// `select` — the option value (falling back to option label when no value matches).
    pub value: Option<String>,
}

/// One act: exactly one handle, exactly one kind, against exactly one revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActRequest {
    pub session_id: String,
    pub revision: u64,
    pub handle: String,
    pub action: ActionKind,
    #[serde(default)]
    pub payload: ActionPayload,
}

/// Evidence of what the act actually did. Returned beside the fresh observation so the caller
/// never has to infer success from the model saying it is done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    ValueFilled {
        label: String,
        from: Option<String>,
        to: String,
    },
    CheckboxToggled {
        label: String,
        from: bool,
        to: bool,
    },
    RadioSelected {
        label: String,
        group: String,
        from: Option<bool>,
        to: bool,
    },
    SelectionChanged {
        label: String,
        from: Option<String>,
        to: String,
    },
    /// A real native form submission: the serialized successful controls are in `fields`, and
    /// `status` is the HTTP status of the navigation the submission caused (0 when the form
    /// submitted without navigating, e.g. a bare `action=""`).
    FormSubmitted {
        form_label: String,
        method: String,
        action: String,
        fields: Vec<(String, String)>,
        submitted: bool,
        status: u16,
    },
    /// Same-document fragment navigation (`status` is the page's own status, unchanged).
    FragmentNavigated {
        from_url: String,
        to_url: String,
    },
    /// A full navigation. `status` is the real HTTP status of the navigation that happened.
    Navigated {
        from_url: String,
        to_url: String,
        status: u16,
    },
    /// A button with no native submit semantics was pressed. `submitted: false` is the honest
    /// report: without a JS handler there is nothing else this backend can do, and it says so.
    ButtonActivated {
        label: String,
        submitted: bool,
        note: String,
    },
    Focused {
        label: String,
    },
    KeyPressed {
        key: String,
        moved_focus: bool,
        activated: bool,
    },
    Scrolled {
        from: i64,
        to: i64,
        document_height: i64,
    },
}

/// Every rejection, tagged with a stable `code`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ActError {
    UnknownSession {
        session_id: String,
    },
    /// The observation the handle came from is no longer current.
    StaleRevision {
        expected: u64,
        received: u64,
    },
    /// No offered action in this session at this revision has that handle.
    UnknownHandle {
        handle: String,
    },
    /// The handle is live in a *different* session — rejected explicitly instead of being
    /// reported as an unknown handle, so cross-session use is visible in the log.
    CrossSession {
        owner_session: String,
    },
    /// The handle exists but not for this kind (e.g. `fill` on a link).
    Unsupported {
        kind: String,
        reason: String,
    },
    Disabled {
        label: String,
    },
    ReadOnly {
        label: String,
    },
    InvalidPayload {
        reason: String,
    },
    NavigationFailed {
        url: String,
        reason: String,
    },
    NoDocument,
    /// The act was refused before any side effect; included so a caller can prove ordering.
    RejectedBeforeEffect {
        reason: String,
    },
}

impl ActError {
    pub fn code(&self) -> &'static str {
        match self {
            ActError::UnknownSession { .. } => "unknown_session",
            ActError::StaleRevision { .. } => "stale_revision",
            ActError::UnknownHandle { .. } => "unknown_handle",
            ActError::CrossSession { .. } => "cross_session",
            ActError::Unsupported { .. } => "unsupported",
            ActError::Disabled { .. } => "disabled",
            ActError::ReadOnly { .. } => "readonly",
            ActError::InvalidPayload { .. } => "invalid_payload",
            ActError::NavigationFailed { .. } => "navigation_failed",
            ActError::NoDocument => "no_document",
            ActError::RejectedBeforeEffect { .. } => "rejected_before_effect",
        }
    }
}

impl std::fmt::Display for ActError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self)
    }
}

/// A successful act: the effect that happened, plus the observation *after* it (new revision,
/// new handles).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActResponse {
    pub effect: Effect,
    pub observation: Observation,
}

/// The JSONL request envelope. `id` is echoed verbatim so a caller can correlate a reply with
/// its request by id — never by arrival order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(flatten)]
    pub op: Op,
}

/// The operations, one per line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Fetch a URL through webfold's own transport and observe the resulting document.
    Open {
        session_id: String,
        url: String,
    },
    /// Parse a document from an HTML string with the native parser (`headless::build_dom_tree`).
    LoadHtml {
        session_id: String,
        url: String,
        html: String,
    },
    /// Re-observe the session's current document. Handles from the previous observation are gone.
    Observe {
        session_id: String,
    },
    Act {
        request: ActRequest,
    },
    Close {
        session_id: String,
    },
    /// Static capability + backend identity, no session needed.
    Capabilities,
}

/// The JSONL response envelope. Exactly one of `observation`/`effect`/`capabilities` is set on
/// success; `error` carries an [`ActError`] on rejection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<BackendIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation: Option<Observation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ActError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Response {
    pub fn ok_observation(id: Option<String>, observation: Observation) -> Self {
        Self {
            id,
            ok: true,
            backend: Some(observation.backend.clone()),
            capabilities: Some(observation.capabilities.clone()),
            observation: Some(observation),
            effect: None,
            error: None,
            note: None,
        }
    }

    pub fn ok_act(id: Option<String>, response: ActResponse) -> Self {
        Self {
            id,
            ok: true,
            backend: Some(response.observation.backend.clone()),
            capabilities: Some(response.observation.capabilities.clone()),
            observation: Some(response.observation),
            effect: Some(response.effect),
            error: None,
            note: None,
        }
    }

    pub fn ok_note(id: Option<String>, backend: BackendIdentity, note: String) -> Self {
        Self {
            id,
            ok: true,
            backend: Some(backend),
            capabilities: Some(Capabilities::default()),
            observation: None,
            effect: None,
            error: None,
            note: Some(note),
        }
    }

    pub fn err(id: Option<String>, error: ActError) -> Self {
        Self {
            id,
            ok: false,
            backend: Some(BackendIdentity::default()),
            capabilities: None,
            observation: None,
            effect: None,
            error: Some(error),
            note: None,
        }
    }
}
