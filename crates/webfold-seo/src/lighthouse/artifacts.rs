//! Everything gathered for one page. This file owns `Artifacts` and `gather`.
//!
//! The names follow Lighthouse's artifacts (`webfold-marketing docs/competitors/seo-incumbents/lighthouse-engine.md`,
//! "Artifacts") so an audit ported from Lighthouse reads the same data. The values come from
//! webfold: `gather` is a pure function of the site audit's inputs for one page (the crawled page,
//! and the facts of every `seo_probe` collector). It opens no socket; a fact a collector does not
//! hold yet is added to that collector, not fetched here.
//!
//! Every list is empty and every option `None` when the fact was not gathered. `gaps` names what
//! was not gathered, so an audit can return "not applicable" or an error with the reason and never
//! pass on missing data.

use super::Settings;

mod context;
mod document;
mod elements;
mod features;
mod issues;
mod network;
mod scripts;
mod stacks;
#[cfg(test)]
mod tests;
mod timing;

use context::{gap, Ctx};

/// One fact a collector could not gather: a typed name, so an audit can ask for exactly the facts
/// it reads and ignore the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fact {
    /// The artifact, in Lighthouse's spelling (`NetworkRequests`, `InspectorIssues`).
    pub artifact: &'static str,
    /// The fact's name within the artifact (`redirect_hops`, `heavy_ad`).
    pub name: &'static str,
}

/// A missing fact with the collector's explanation of why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub artifact: &'static str,
    pub fact: &'static str,
    pub detail: String,
    /// True when only some items of the fact are missing and the artifact still computes over the
    /// rest. A partial gap is a run warning; it does not turn an audit into an Error.
    pub partial: bool,
}

impl Gap {
    /// A gap for `fact` with the collector's explanation.
    pub fn new(fact: Fact, detail: &str) -> Self {
        Self {
            artifact: fact.artifact,
            fact: fact.name,
            detail: detail.to_string(),
            partial: false,
        }
    }

    /// A gap that leaves the fact usable: some items are missing, the rest are computed over.
    pub fn partial(fact: Fact, detail: &str) -> Self {
        Self {
            partial: true,
            ..Self::new(fact, detail)
        }
    }

    /// The line written to the report: `artifact: detail`.
    pub fn render(&self) -> String {
        format!("{}: {}", self.artifact, self.detail)
    }

    /// True when this gap is the given fact.
    pub fn is(&self, fact: Fact) -> bool {
        self.artifact == fact.artifact && self.fact == fact.name
    }
}

/// Every fact a collector can report missing. Producers pass one of these to `gap`; audits name
/// the ones they read. Both sides use this list, so a fact name cannot drift between them.
pub mod facts {
    use super::Fact;

    macro_rules! fact {
        ($name:ident, $artifact:literal, $fact:literal) => {
            pub const $name: Fact = Fact {
                artifact: $artifact,
                name: $fact,
            };
        };
    }

    fact!(DOCTYPE_COMPAT, "Doctype", "compat_mode");
    fact!(ANCHOR_LISTENERS, "AnchorElements", "listeners");
    fact!(LLMS_REQUEST, "LlmsTxt", "requested");
    fact!(LLMS_BODY, "LlmsTxt", "body");
    fact!(ROBOTS_REQUEST, "RobotsTxt", "requested");
    fact!(AGENT_DISCOVERY, "AgentResourceDiscovery", "probed");
    fact!(IMAGE_LAYOUT, "ImageElements", "layout");
    fact!(IMAGE_SIZES, "ImageElements", "displayed_size");
    fact!(INPUT_LAYOUT, "Inputs", "layout");
    fact!(LCP_ELEMENT, "TraceElements", "lcp");
    fact!(LAYOUT_SHIFTS, "TraceElements", "layout_shifts");
    fact!(ANIMATIONS, "TraceElements", "animations");
    fact!(CONSOLE_COLLECTED, "ConsoleMessages", "collected");
    fact!(CONSOLE_LINES, "ConsoleMessages", "line_numbers");
    fact!(BF_UNLOAD, "BFCacheFailures", "unload_handlers");
    fact!(BF_BLOCKERS, "BFCacheFailures", "blockers");
    fact!(HEAVY_AD, "InspectorIssues", "heavy_ad");
    fact!(CORS_RESPONSES, "InspectorIssues", "cors_responses");
    fact!(WEBMCP_TOOLS, "WebMcpSchemaIssues", "tools");
    fact!(WEBMCP_FORMS, "WebMCP", "forms");
    fact!(REDIRECT_TIMING, "NetworkRequests", "redirect_timing");
    fact!(REDIRECT_HOPS, "NetworkRequests", "redirect_hops");
    fact!(SCRIPT_INITIATOR, "NetworkRequests", "initiator");
    fact!(RESPONSE_FACTS, "NetworkRequests", "response_facts");
    fact!(SUBRESOURCE_TIMING, "NetworkRequests", "timing");
    fact!(START_TIMES, "NetworkRequests", "start_times");
    fact!(SCRIPT_FETCHES, "NetworkRequests", "script_fetches");
    fact!(CONNECTION_REUSE, "NetworkRequests", "connection_reuse");
    fact!(RESPONSE_HEAD, "NetworkRequests", "response_head");
    fact!(TTFB, "ObservedTimings", "ttfb");
    fact!(JS_EVALUATION, "JsUsage", "evaluation");
    fact!(CSS_RULE_USAGE, "CSSUsage", "rule_usage");
    fact!(CSS_RULE_USAGE_PARTIAL, "CSSUsage", "rule_usage_partial");
    fact!(CSS_UNUSED_BOUND, "CSSUsage", "unused_bytes_bound");
    fact!(FONT_FACE_RULES, "FontFace", "rules");
    fact!(SOURCE_MAPS, "SourceMaps", "fetched");
    fact!(MAIN_THREAD, "MainThreadTasks", "measured");
    fact!(FORCED_REFLOW, "MainThreadTasks", "forced_reflow");
    fact!(USER_TIMINGS, "UserTimings", "marks");
    fact!(
        DOM_LOAD_TIMES,
        "ObservedTimings",
        "dom_content_loaded_and_load"
    );
    fact!(VITALS, "ObservedTimings", "vitals");
    fact!(VISUAL_PROGRESS, "ObservedTimings", "visual_progress");
    fact!(FIRST_PAINT, "ObservedTimings", "first_paint");
    fact!(IMAGE_REQUEST, "ObservedTimings", "image_request");
    fact!(VISIBLE_BLOCKS, "ObservedTimings", "visible_blocks");
    fact!(AXE_LAYOUT, "Accessibility", "layout");
    fact!(AXE_RUN, "Accessibility", "axe_run");
}

/// What webfold gathered for one page.
#[derive(Debug, Clone, Default)]
pub struct Artifacts {
    /// Why gathering failed or was skipped as a whole, when it was.
    pub error: Option<String>,
    /// Facts that could not be gathered. Each names its artifact and fact, so an audit errors only
    /// for a fact it reads. `render` gives the line written to the report.
    pub gaps: Vec<Gap>,
    pub url: UrlArtifact,
    pub host_user_agent: String,
    /// The emulated viewport: 412 x 823 at 1.75 for mobile, 1350 x 940 at 1 for desktop.
    pub viewport: ViewportDimensions,
    /// The HTML as served.
    pub main_document_content: String,
    /// The HTML after scripts ran. Empty when the page was not rendered.
    pub rendered_html: String,
    /// The final screenshot of the first page at the form factor's viewport, as PNG. None for other
    /// pages, and when the renderer did not produce one.
    pub final_screenshot: Option<Vec<u8>>,
    /// Pixel size of `final_screenshot`.
    pub screenshot_width: u32,
    pub screenshot_height: u32,
    /// True when the render collector ran the page's scripts without error.
    pub rendered: bool,
    /// Permission requests the page made while it loaded, one entry per kind (`geolocation`,
    /// `notifications`). Empty when the page made none, or was not rendered.
    pub permission_requests: Vec<String>,
    /// HTTP status and response headers of the main document.
    pub main_document_status: u16,
    pub main_document_headers: Vec<(String, String)>,
    pub doctype: Option<Doctype>,
    pub meta_elements: Vec<MetaElement>,
    pub link_elements: Vec<LinkElement>,
    pub anchor_elements: Vec<AnchorElement>,
    pub image_elements: Vec<ImageElement>,
    pub iframe_elements: Vec<IframeElement>,
    pub inputs: Vec<InputElement>,
    pub scripts: Vec<ScriptArtifact>,
    pub stylesheets: Vec<StylesheetArtifact>,
    pub font_faces: Vec<FontFace>,
    pub console_messages: Vec<ConsoleMessage>,
    pub robots_txt: FetchedText,
    pub llms_txt: FetchedText,
    /// Every request the page load made, the main document first.
    pub network_requests: Vec<NetworkRequest>,
    /// Main-thread work at the reference host's speed (no slowdown applied): webfold's measured work, with script
    /// execution calibrated to the reference host when `script_calibration` is set.
    pub main_thread_tasks: Vec<MainThreadTask>,
    /// How script execution was scaled to the reference host. None when no benchmark index was measured.
    pub script_calibration: Option<ScriptCalibration>,
    pub dom_stats: DomStats,
    pub trace_elements: TraceElements,
    pub accessibility: Accessibility,
    pub stacks: Vec<Stack>,
    pub source_maps: Vec<SourceMap>,
    pub bf_cache_failures: Vec<BfCacheFailure>,
    pub inspector_issues: InspectorIssues,
    pub web_mcp: WebMcp,
    pub agent_resource_discovery: Option<FetchedText>,
    pub user_timings: Vec<UserTiming>,
    /// Web platform features the page used, by their web-features id (`container-queries`,
    /// `has`, ...), found by scanning the page's CSS, markup and script API use.
    pub feature_usage: Vec<String>,
    /// Timings webfold observed on this host, unthrottled.
    pub observed: ObservedTimings,
}

#[derive(Debug, Clone, Default)]
pub struct UrlArtifact {
    pub requested_url: String,
    /// The URL of the document after redirects.
    pub main_document_url: String,
    pub final_displayed_url: String,
}

#[derive(Debug, Clone, Default)]
pub struct ViewportDimensions {
    pub inner_width: u32,
    pub inner_height: u32,
    pub device_pixel_ratio: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Doctype {
    pub name: String,
    pub public_id: String,
    pub system_id: String,
    /// `CSS1Compat` (standards) or `BackCompat` (quirks).
    pub document_compat_mode: String,
}

#[derive(Debug, Clone, Default)]
pub struct MetaElement {
    pub name: Option<String>,
    pub http_equiv: Option<String>,
    pub property: Option<String>,
    pub charset: Option<String>,
    pub content: Option<String>,
    pub selector: String,
}

#[derive(Debug, Clone, Default)]
pub struct LinkElement {
    pub rel: String,
    pub href: Option<String>,
    /// The href exactly as written.
    pub href_raw: Option<String>,
    pub hreflang: Option<String>,
    pub as_attr: Option<String>,
    pub crossorigin: Option<String>,
    pub media: Option<String>,
    pub fetchpriority: Option<String>,
    /// `head`, `body` or `headers` (a `Link:` response header).
    pub source: &'static str,
    pub selector: String,
}

#[derive(Debug, Clone, Default)]
pub struct AnchorElement {
    /// The resolved href; empty when there is none.
    pub href: String,
    pub raw_href: String,
    pub text: String,
    pub rel: String,
    pub role: Option<String>,
    pub name: Option<String>,
    pub id: Option<String>,
    pub target: Option<String>,
    pub onclick: Option<String>,
    /// The anchor has an `href` attribute at all (an empty one counts).
    pub has_href: bool,
    /// Names of every attribute the anchor has, lowercased, in document order.
    pub attribute_names: Vec<String>,
    /// The `lang` in effect for the anchor's text.
    pub text_lang: Option<String>,
    /// Event types with a listener on the anchor (`click`, ...), where the engine knows them.
    pub listeners: Vec<String>,
    pub selector: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Default)]
pub struct ImageElement {
    pub src: String,
    pub selector: String,
    pub snippet: String,
    pub alt: Option<String>,
    /// CSS pixels on the emulated viewport.
    pub displayed_width: u32,
    pub displayed_height: u32,
    pub natural_width: Option<u32>,
    pub natural_height: Option<u32>,
    pub attribute_width: Option<String>,
    pub attribute_height: Option<String>,
    /// Width and height both fixed by CSS (so the image reserves its space without attributes).
    pub css_sized: bool,
    /// A CSS `background-image`, not an `<img>`.
    pub is_css: bool,
    pub is_picture: bool,
    pub has_srcset: bool,
    pub loading: Option<String>,
    pub fetch_priority: Option<String>,
    pub in_viewport: bool,
    pub mime_type: Option<String>,
    /// Bytes on the wire and after decoding the content encoding.
    pub transfer_size: Option<u64>,
    pub resource_size: Option<u64>,
    pub animated: Option<bool>,
    /// Computed `object-fit` and `image-rendering`.
    pub object_fit: Option<String>,
    pub image_rendering: Option<String>,
    /// Computed `position` and CSS `aspect-ratio`, as written.
    pub position: Option<String>,
    pub aspect_ratio: Option<String>,
    /// The `srcset` attribute as written.
    pub srcset: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct IframeElement {
    pub src: String,
    pub title: Option<String>,
    pub loading: Option<String>,
    pub selector: String,
}

#[derive(Debug, Clone, Default)]
pub struct InputElement {
    pub tag: String,
    pub input_type: Option<String>,
    pub name: Option<String>,
    pub id: Option<String>,
    pub autocomplete: Option<String>,
    pub placeholder: Option<String>,
    pub labels: Vec<String>,
    /// A paste handler on the field (attribute or listener) that cancels the paste.
    pub prevents_paste: bool,
    /// Declared on the enclosing form: the WebMCP `toolname` and `tooldescription` attributes.
    pub form_tool_name: Option<String>,
    pub form_tool_description: Option<String>,
    pub selector: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptArtifact {
    /// Empty for an inline script.
    pub url: String,
    pub inline: bool,
    pub is_module: bool,
    pub is_async: bool,
    pub is_defer: bool,
    pub in_head: bool,
    /// The source text, kept for first-party and third-party scripts alike, up to the collector's
    /// cap; `None` when it was not kept.
    pub content: Option<String>,
    pub resource_size: u64,
    pub transfer_size: u64,
    /// Bytes of the source the engine executed during load; `None` when unknown.
    pub executed_bytes: Option<u64>,
    /// Time the engine spent evaluating this script at host speed.
    pub evaluate_ms: Option<f64>,
    /// The `sourceMappingURL` the script names.
    pub source_map_url: Option<String>,
    /// Length of the source in characters.
    pub length: u64,
    /// Same site as the main document.
    pub first_party: bool,
}

#[derive(Debug, Clone, Default)]
pub struct StylesheetArtifact {
    /// Empty for an inline `<style>`.
    pub url: String,
    pub inline: bool,
    pub media: Option<String>,
    pub content: Option<String>,
    pub resource_size: u64,
    pub transfer_size: u64,
    /// Bytes of rules that matched no element on the page; `None` when not computed.
    pub unused_bytes: Option<u64>,
    pub render_blocking: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FontFace {
    pub family: String,
    pub src: Option<String>,
    pub font_display: Option<String>,
    /// The font file was requested during load.
    pub loaded: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ConsoleMessage {
    /// `error`, `warning`, `info`, `log` or `debug`.
    pub level: String,
    /// `console.error`, `exception`, `network`, `deprecation`, `violation`, `security` or `other`.
    pub source: String,
    pub text: String,
    pub url: Option<String>,
    pub line: Option<u32>,
}

/// A text file fetched from the origin (`robots.txt`, `llms.txt`, an agent discovery document).
#[derive(Debug, Clone, Default)]
pub struct FetchedText {
    /// 0 when the file was not requested or the request failed.
    pub status: u16,
    pub content: Option<String>,
    pub content_type: Option<String>,
    pub url: String,
    pub error: Option<String>,
}

/// Lighthouse's resource types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResourceType {
    Document,
    Stylesheet,
    Script,
    Image,
    Font,
    Media,
    Xhr,
    Fetch,
    Manifest,
    #[default]
    Other,
}

impl ResourceType {
    /// The string Lighthouse writes (`Document`, `Stylesheet`, ...).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Document => "Document",
            Self::Stylesheet => "Stylesheet",
            Self::Script => "Script",
            Self::Image => "Image",
            Self::Font => "Font",
            Self::Media => "Media",
            Self::Xhr => "XHR",
            Self::Fetch => "Fetch",
            Self::Manifest => "Manifest",
            Self::Other => "Other",
        }
    }
}

/// Chrome's request priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    VeryLow,
    Low,
    #[default]
    Medium,
    High,
    VeryHigh,
}

/// One request of the page load. Times are milliseconds from navigation start, observed by
/// webfold on this host without throttling.
#[derive(Debug, Clone, Default)]
pub struct NetworkRequest {
    /// Index of this request in `Artifacts::network_requests`.
    pub id: usize,
    pub url: String,
    pub resource_type: ResourceType,
    pub status: u16,
    pub failed: bool,
    pub mime_type: Option<String>,
    /// `http/1.1`, `h2` or `h3`.
    pub protocol: Option<String>,
    pub priority: Priority,
    pub is_secure: bool,
    /// Bytes on the wire (headers and encoded body) and the decoded body size.
    pub transfer_size: u64,
    pub resource_size: u64,
    pub start_ms: f64,
    pub response_headers_ms: f64,
    pub end_ms: f64,
    /// Time the server took to answer, without connection setup, where webfold measured it.
    pub server_response_ms: Option<f64>,
    /// The request reused an open connection.
    pub connection_reused: bool,
    pub from_cache: bool,
    /// The request that caused this one (the document for a parser-found resource, a stylesheet
    /// for an `@import` or a font, a script for a script-injected resource).
    pub initiator: Option<usize>,
    /// `parser`, `script`, `preload`, `redirect` or `other`.
    pub initiator_type: &'static str,
    /// The request this one redirected to.
    pub redirect_destination: Option<usize>,
    /// Blocks first paint: a stylesheet in the head without a non-matching media query, or a
    /// parser-blocking script.
    pub render_blocking: bool,
    pub response_headers: Vec<(String, String)>,
    /// Same site (registrable domain) as the main document.
    pub first_party: bool,
    /// The third-party entity name when webfold recognises the host (`Google Analytics`, ...).
    pub entity: Option<String>,
}

/// The scaling of script execution to Lighthouse's reference host (see `scripts::main_thread_tasks`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptCalibration {
    /// webfold's own benchmark index, measured in the page runtime.
    pub interpreter_index: f64,
    /// Lighthouse's reference index for the default simulated throttling.
    pub reference_index: f64,
    /// `interpreter_index / reference_index`: execution time is multiplied by this.
    pub factor: f64,
    /// Scripts whose execution was scaled.
    pub scaled_tasks: usize,
    /// Scripts that waited on the page's clock and were left as measured.
    pub clock_bound_tasks: usize,
}

/// One stretch of main-thread work, at the reference host's speed.
#[derive(Debug, Clone, Default)]
pub struct MainThreadTask {
    pub start_ms: f64,
    pub duration_ms: f64,
    /// Lighthouse's task groups: `scriptEvaluation`, `scriptParseCompile`, `styleLayout`,
    /// `paintCompositeRender`, `parseHTML`, `garbageCollection` or `other`.
    pub group: &'static str,
    /// The script or document the work is attributed to.
    pub url: Option<String>,
    /// The work forced a synchronous layout from script.
    pub forced_reflow: bool,
    /// Milliseconds of the work spent in the layouts it forced, on webfold's layout engine. Part of `duration_ms`.
    pub forced_layout_ms: f64,
}

#[derive(Debug, Clone, Default)]
pub struct DomStats {
    pub total_body_elements: usize,
    pub max_depth: usize,
    pub max_depth_selector: Option<String>,
    pub max_children: usize,
    pub max_children_selector: Option<String>,
}

/// Elements tied to a metric.
#[derive(Debug, Clone, Default)]
pub struct TraceElements {
    pub lcp: Option<LcpElement>,
    pub layout_shifts: Vec<LayoutShift>,
    /// Elements with a CSS animation or transition that cannot be composited (it animates a
    /// property other than transform, opacity or filter).
    pub non_composited_animations: Vec<AnimatedElement>,
}

#[derive(Debug, Clone, Default)]
pub struct LcpElement {
    pub selector: String,
    pub snippet: String,
    /// `image` or `text`.
    pub kind: String,
    /// The image request, when the element is an image.
    pub request: Option<usize>,
    /// The image is named in the served HTML (not added by script or CSS).
    pub discoverable_in_html: bool,
    pub lazy_loaded: bool,
    pub fetch_priority_high: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LayoutShift {
    pub selector: String,
    pub snippet: String,
    pub score: f64,
    /// `unsized-image`, `web-font`, `injected-content`, `late-stylesheet` or `unknown`.
    pub cause: &'static str,
    pub cause_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AnimatedElement {
    pub selector: String,
    pub snippet: String,
    pub animation_name: Option<String>,
    pub properties: Vec<String>,
}

/// The result of webfold's accessibility rules, in axe-core's shape. Rule ids are axe's.
#[derive(Debug, Clone, Default)]
pub struct Accessibility {
    pub violations: Vec<AxeRuleResult>,
    /// Rules that could not decide; Lighthouse shows them as failures with a note.
    pub incomplete: Vec<AxeRuleResult>,
    /// Ids of rules that ran and found nothing wrong.
    pub passes: Vec<String>,
    /// Ids of rules with nothing to test on this page.
    pub not_applicable: Vec<String>,
    /// The version string reported in the result (`webfold-axe/<n>`).
    pub version: String,
    /// Advisory sufficient-technique observations; independent of axe and scores.
    pub technique_observations: Vec<TechniqueObservation>,
}

#[derive(Debug, Clone)]
pub struct TechniqueObservation {
    pub id: &'static str,
    pub criterion: &'static str,
    pub node: AxeNode,
}

#[derive(Debug, Clone, Default)]
pub struct AxeRuleResult {
    /// The axe rule id (`color-contrast`, `aria-allowed-attr`, ...).
    pub id: String,
    /// `minor`, `moderate`, `serious` or `critical`.
    pub impact: Option<&'static str>,
    pub tags: Vec<&'static str>,
    /// One sentence on what the rule checks.
    pub help: String,
    pub nodes: Vec<AxeNode>,
}

#[derive(Debug, Clone, Default)]
pub struct AxeNode {
    pub selector: String,
    pub snippet: String,
    /// What is wrong with this node and how to fix it.
    pub explanation: String,
    /// Other elements involved (the duplicate, the label, ...), as selectors.
    pub related: Vec<String>,
}

/// A detected library or framework.
#[derive(Debug, Clone, Default)]
pub struct Stack {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub npm: Option<String>,
    /// `js` for a JavaScript library, `other` for anything else (a CMS, a server).
    pub detector: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    pub script_url: String,
    pub map_url: Option<String>,
    pub status: u16,
    /// The map parsed and has `sources` and `mappings`.
    pub valid: bool,
    pub sources: Vec<String>,
    /// Entries of `sourcesContent` that are missing.
    pub missing_sources_content: usize,
    pub error: Option<String>,
    /// Generated bytes per source, decoded from the map's mappings. Empty when not decoded.
    pub source_sizes: Vec<(String, u64)>,
}

#[derive(Debug, Clone, Default)]
pub struct BfCacheFailure {
    /// Chrome's reason name where there is one (`UnloadHandlerExistsInMainFrame`,
    /// `MainResourceHasCacheControlNoStore`, ...).
    pub reason: String,
    /// `PageSupportNeeded` (the page can fix it), `SupportPending` or `Circumstantial`.
    pub kind: &'static str,
    pub explanation: String,
}

/// What Chrome reports as DevTools issues, found by webfold's own checks.
#[derive(Debug, Clone, Default)]
pub struct InspectorIssues {
    pub mixed_content: Vec<IssueEntry>,
    /// Cookies set without `SameSite`, `Secure` or with other problems, and third-party cookies.
    pub cookie: Vec<IssueEntry>,
    pub third_party_cookies: Vec<IssueEntry>,
    pub content_security_policy: Vec<IssueEntry>,
    pub deprecation: Vec<IssueEntry>,
    pub quirks_mode: Vec<IssueEntry>,
    pub blocked_by_response: Vec<IssueEntry>,
    pub cors: Vec<IssueEntry>,
    pub heavy_ad: Vec<IssueEntry>,
    pub generic: Vec<IssueEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct IssueEntry {
    pub kind: String,
    pub url: Option<String>,
    pub detail: String,
    /// For a cookie issue: the cookie's name, domain and path. Never its value.
    pub cookie_name: Option<String>,
    pub cookie_domain: Option<String>,
    pub cookie_path: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct WebMcp {
    /// Tools the page registered from script (`navigator.modelContext.registerTool` and
    /// `provideContext`) or declared on forms (`toolname`).
    pub tools: Vec<WebMcpTool>,
    /// The engine exposes `navigator.modelContext` to the page.
    pub is_supported: bool,
    pub schema_issues: Vec<IssueEntry>,
    /// Forms on the page, with whether each declares a tool.
    pub forms: Vec<WebMcpForm>,
}

#[derive(Debug, Clone, Default)]
pub struct WebMcpTool {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Option<serde_json::Value>,
    /// `script` or `form`.
    pub source: &'static str,
    pub selector: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WebMcpForm {
    pub selector: String,
    pub snippet: String,
    pub tool_name: Option<String>,
    pub tool_description: Option<String>,
    pub field_count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct UserTiming {
    pub name: String,
    /// `mark` or `measure`.
    pub kind: &'static str,
    pub start_ms: f64,
    pub duration_ms: f64,
}

/// What one above-the-fold block waits for before it counts as painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    /// A text block with no web font: it paints at first paint.
    FirstPaint,
    /// An image, or a text block whose font arrives: it paints when this request (an index into
    /// `Artifacts::network_requests`) ends.
    Request(usize),
    /// An image with no request: it counts at the end of the document.
    DocumentEnd,
}

/// One above-the-fold block: its area and its completion. The simulation times the completion on
/// its own clock; the observed progress times it on the host's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualBlock {
    pub area: f64,
    pub completion: Completion,
}

/// What webfold observed on this host, unthrottled. `None` when not observed.
#[derive(Debug, Clone, Default)]
pub struct ObservedTimings {
    pub ttfb_ms: Option<f64>,
    pub fcp_ms: Option<f64>,
    pub lcp_ms: Option<f64>,
    pub dom_content_loaded_ms: Option<f64>,
    pub load_ms: Option<f64>,
    pub cls: Option<f64>,
    /// The slowest interaction webfold dispatched, when it dispatched any.
    pub inp_ms: Option<f64>,
    /// The phases of the slowest dispatched interaction, modelled from the task list and the handler time.
    pub inp_phases: Option<InpPhases>,
    /// Share of the final above-the-fold content painted at each time, ascending, ending at 1.0.
    pub visual_progress: Vec<(f64, f64)>,
    /// The above-the-fold blocks and their completions, for the simulated progress.
    pub visual_blocks: Vec<VisualBlock>,
}

/// The three phases of an interaction's latency. Input delay is the main thread's remaining busy time
/// at dispatch; processing is the handler's time; presentation delay is one frame plus any forced layout.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InpPhases {
    /// The interaction's element selector, as the render collector names it.
    pub selector: String,
    pub input_delay_ms: f64,
    pub processing_ms: f64,
    pub presentation_delay_ms: f64,
}

/// Build the artifacts of page `page` of the audit from what the collectors hold.
pub fn gather(
    inputs: &crate::seo_audit::SiteInputs,
    page: usize,
    settings: &Settings,
) -> Artifacts {
    let cx = match Ctx::new(inputs, page, settings) {
        Ok(cx) => cx,
        Err(reason) => {
            return Artifacts {
                error: Some(reason),
                ..Artifacts::default()
            }
        }
    };
    if cx.page.status == 0 {
        return Artifacts {
            error: Some(format!("the page was not fetched: {}", cx.page.url)),
            url: document::url_artifact(&cx),
            host_user_agent: document::HOST_USER_AGENT.to_string(),
            viewport: document::viewport(&cx),
            ..Artifacts::default()
        };
    }
    let mut gaps: Vec<Gap> = Vec::new();
    let (requests, doc) = network::network_requests(&cx, &mut gaps);
    let (main_thread_tasks, script_calibration) =
        scripts::main_thread_tasks(&cx, doc.end, &mut gaps);
    let mut observed = timing::observed(&cx, &requests, doc, &mut gaps);
    observed.inp_phases = timing::inp_phases(&cx, &main_thread_tasks, doc.end);
    let trace_elements = elements::trace_elements(&cx, &requests, &mut gaps);
    let accessibility = accessibility(&cx, &mut gaps);
    let doctype = document::doctype(&cx, &mut gaps);
    let anchor_elements = document::anchor_elements(&cx, &mut gaps);
    let image_elements = elements::image_elements(&cx, &mut gaps);
    let inputs_v = elements::inputs(&cx, &mut gaps);
    let scripts_v = scripts::scripts(&cx, &mut gaps);
    let stylesheets = scripts::stylesheets(&cx, &mut gaps);
    let font_faces = scripts::font_faces(&cx, &requests, &mut gaps);
    let source_maps = scripts::source_maps(&cx, &mut gaps);
    let console_messages = issues::console_messages(&cx, &mut gaps);
    let bf_cache_failures = issues::bf_cache_failures(&cx, &mut gaps);
    let inspector_issues = issues::inspector_issues(&cx, &requests, &mut gaps);
    let web_mcp = issues::web_mcp(&cx, &mut gaps);
    let robots_txt = document::robots_txt(&cx, &mut gaps);
    let llms_txt = document::llms_txt(&cx, &mut gaps);
    let agent_resource_discovery = document::agent_resource_discovery(&cx, &mut gaps);
    let user_timings = scripts::user_timings(&cx, &mut gaps);
    Artifacts {
        error: None,
        url: document::url_artifact(&cx),
        host_user_agent: document::HOST_USER_AGENT.to_string(),
        viewport: document::viewport(&cx),
        main_document_content: cx.page.html.clone(),
        rendered_html: cx.rendered_html.clone(),
        final_screenshot: final_screenshot(&cx),
        screenshot_width: final_shot(&cx).map_or(0, |f| f.width),
        screenshot_height: final_shot(&cx).map_or(0, |f| f.height),
        rendered: cx.render.is_some(),
        permission_requests: cx
            .render
            .map(|r| r.permission_requests.clone())
            .unwrap_or_default(),
        main_document_status: cx.page.status,
        main_document_headers: cx.page.headers.clone(),
        doctype,
        meta_elements: document::meta_elements(&cx),
        link_elements: document::link_elements(&cx),
        anchor_elements,
        image_elements,
        iframe_elements: document::iframe_elements(&cx),
        inputs: inputs_v,
        scripts: scripts_v,
        stylesheets,
        font_faces,
        console_messages,
        robots_txt,
        llms_txt,
        network_requests: requests,
        main_thread_tasks,
        script_calibration,
        dom_stats: document::dom_stats(&cx),
        trace_elements,
        accessibility,
        stacks: stacks::stacks(&cx),
        source_maps,
        bf_cache_failures,
        inspector_issues,
        web_mcp,
        agent_resource_discovery,
        user_timings,
        feature_usage: features::feature_usage(&cx),
        observed,
        gaps,
    }
}

/// The layout facts of the form factor's Lighthouse viewport, as `ScreenshotFact`, for the final
/// screenshot: 412 x 823 on mobile, 1350 x 940 on desktop. None unless the layout captured one.
fn final_shot<'a>(cx: &'a Ctx<'_>) -> Option<&'a crate::seo_probe::layoutfacts::ScreenshotFact> {
    let layout = cx.layout?;
    if cx.mobile() {
        layout.final_screenshot_mobile.as_ref()
    } else {
        layout.final_screenshot_desktop.as_ref()
    }
}

/// The PNG of the final screenshot at the form factor's viewport, when the layout captured one.
fn final_screenshot(cx: &Ctx<'_>) -> Option<Vec<u8>> {
    final_shot(cx).map(|f| f.png.clone())
}

/// The accessibility result of the layout collector's axe run at the form factor's Lighthouse
/// viewport: 412 x 823 on mobile, 1350 x 940 on desktop.
fn accessibility(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Accessibility {
    let Some(layout) = cx.layout else {
        gap(
            gaps,
            facts::AXE_LAYOUT,
            "the layout collector did not run, so axe did not run",
        );
        return Accessibility::default();
    };
    let axe = if cx.mobile() {
        &layout.axe
    } else {
        &layout.axe_desktop
    };
    if axe.version.is_empty() {
        gap(
            gaps,
            facts::AXE_RUN,
            "the axe run did not complete for this page",
        );
    }
    axe.clone()
}
