//! Capability report: which CDP methods webfold implements, which it merely acknowledges, and
//! which it refuses. `dispatch.rs` is the authority; `tests.rs` checks every arm of its match
//! against these tables (and every table entry against the match) so the report cannot drift.

use super::*;

/// Methods with a real implementation (state changes, data from the engine, or events).
pub(super) const IMPLEMENTED: &[&str] = &[
    "webfold.getCapabilities",
    "Browser.getVersion",
    "Target.setDiscoverTargets",
    "Target.createTarget",
    "Target.closeTarget",
    "Target.attachToTarget",
    "Target.setAutoAttach",
    "Target.getTargets",
    "Target.getTargetInfo",
    "Runtime.enable",
    "Runtime.evaluate",
    "Runtime.callFunctionOn",
    "Runtime.getProperties",
    "Page.navigate",
    "Page.createIsolatedWorld",
    "Page.reload",
    "Page.getFrameTree",
    "Page.getResourceTree",
    "Page.getNavigationHistory",
    "Page.navigateToHistoryEntry",
    "Page.captureScreenshot",
    "Page.printToPDF",
    "Page.setLifecycleEventsEnabled",
    "Page.addScriptToEvaluateOnNewDocument",
    "Page.removeScriptToEvaluateOnNewDocument",
    "Page.setDocumentContent",
    "Page.bringToFront",
    "Page.handleJavaScriptDialog",
    "Page.setInterceptFileChooserDialog",
    "Runtime.addBinding",
    "Runtime.removeBinding",
    "DOM.getDocument",
    "DOM.requestChildNodes",
    "DOM.querySelector",
    "DOM.querySelectorAll",
    "DOM.getOuterHTML",
    "DOM.describeNode",
    "DOM.resolveNode",
    "DOM.getAttributes",
    "DOM.focus",
    "DOM.setFileInputFiles",
    "DOM.getFrameOwner",
    "DOM.getNodeForLocation",
    "DOM.performSearch",
    "DOM.getSearchResults",
    "DOM.discardSearchResults",
    "DOM.getFlattenedDocument",
    "DOM.getBoxModel",
    "DOM.getContentQuads",
    "DOM.scrollIntoViewIfNeeded",
    "Input.dispatchMouseEvent",
    "Input.dispatchKeyEvent",
    "Input.insertText",
    "Input.dispatchTouchEvent",
    "Target.detachFromTarget",
    "Target.activateTarget",
    "Target.disposeBrowserContext",
    "Target.createBrowserContext",
    "Target.getBrowserContexts",
    "Browser.close",
    "Browser.getWindowForTarget",
    "Browser.getWindowBounds",
    "Browser.setWindowBounds",
    "Browser.grantPermissions",
    "Browser.resetPermissions",
    "webfold.getEmulation",
    "webfold.getHandleStats",
    "Runtime.releaseObject",
    "Runtime.releaseObjectGroup",
    "webfold.auditAccessibility",
    "Accessibility.enable",
    "Accessibility.disable",
    "Accessibility.getFullAXTree",
    "Accessibility.getRootAXNode",
    "Accessibility.getPartialAXTree",
    "Accessibility.queryAXTree",
    "CSS.enable",
    "CSS.disable",
    "CSS.getComputedStyleForNode",
    "CSS.getMatchedStylesForNode",
    "CSS.forcePseudoState",
    "CSS.getPlatformFontsForNode",
    "DOMSnapshot.captureSnapshot",
    "Emulation.canEmulate",
    "Emulation.setDeviceMetricsOverride",
    "Emulation.clearDeviceMetricsOverride",
    "Emulation.setVisibleSize",
    "Emulation.setEmulatedMedia",
    "Emulation.setLocaleOverride",
    "Emulation.setTimezoneOverride",
    "Emulation.setDefaultBackgroundColorOverride",
    "Emulation.setTouchEmulationEnabled",
    "Emulation.setUserAgentOverride",
    "Emulation.setScriptExecutionDisabled",
    "Emulation.setGeolocationOverride",
    "Page.getLayoutMetrics",
    "Network.enable",
    "Network.disable",
    "Network.setExtraHTTPHeaders",
    "Network.setUserAgentOverride",
    "Network.setBlockedURLs",
    "Network.emulateNetworkConditions",
    "Network.getResponseBody",
    "Network.getCookies",
    "Network.getAllCookies",
    "Network.setCookie",
    "Network.setCookies",
    "Network.deleteCookies",
    "Network.clearBrowserCookies",
    "Storage.getCookies",
    "Storage.setCookies",
    "Storage.clearCookies",
    "Fetch.enable",
    "Fetch.disable",
    "Fetch.continueRequest",
    "Fetch.fulfillRequest",
    "Fetch.failRequest",
];

/// Acknowledged no-ops: the request is accepted with `{}` (or a constant) and nothing happens.
/// A client that depends on the effect gets silent non-behaviour, so every entry is reported
/// as such by `webfold.getCapabilities` and in `docs/CDP-CONFORMANCE.md`.
pub(super) const NOOP: &[&str] = &[
    // domain enables that only record the domain as enabled
    "Page.enable",
    "DOM.enable",
    "Console.enable",
    "Security.enable",
    "Overlay.enable",
    "Log.enable",
    "IO.enable",
    "Input.enable",
    "Debugger.enable",
    "Profiler.enable",
    "Tracing.enable",
    "ServiceWorker.enable",
    "Storage.enable",
    "IndexedDB.enable",
    "CacheStorage.enable",
    "Database.enable",
    // constants / stubs with a dedicated arm
    // setup and input methods acknowledged without effect
    "Browser.setDownloadBehavior",
    "Emulation.setFocusEmulationEnabled",
    "Page.setBypassCSP",
    "Page.stopLoading",
    "Runtime.runIfWaitingForDebugger",
    "Network.setCacheDisabled",
    "Network.clearBrowserCache",
    "Network.setBypassServiceWorker",
    "Security.setIgnoreCertificateErrors",
    "Security.setOverrideCertificateErrors",
    "Console.clearMessages",
    "Overlay.setShowFPSCounter",
    "Overlay.setShowPaintRects",
    "IO.read",
    "IO.close",
    "Debugger.setBreakpointByUrl",
    "Debugger.removeBreakpoint",
    "Debugger.resume",
    "Debugger.stepOver",
    "Debugger.pause",
    "Debugger.setPauseOnExceptions",
    "Profiler.start",
    "Profiler.stop",
    "Tracing.start",
    "Tracing.end",
];

/// Methods webfold names and refuses with -32601. (Every method that is on none of the three
/// lists is refused the same way; this list records the ones that were named explicitly.)
/// `Performance`, `Audits` and `WebMCP` were once acknowledged as no-ops; nothing in webfold
/// implements them, so they are refused rather than reported as succeeding.
/// `Page.printToPDF` moved to IMPLEMENTED with the raster PDF writer.
pub(super) const UNSUPPORTED: &[&str] = &[
    "Performance.enable",
    "Audits.enable",
    "WebMCP.enable",
];

pub(super) fn is_noop(method: &str) -> bool {
    NOOP.contains(&method)
}

/// `webfold.getCapabilities` result: the three tables plus the dispatch rule for the rest.
pub(super) fn capability_report() -> Value {
    json!({
        "implemented": IMPLEMENTED,
        "noop": NOOP,
        "unsupported": UNSUPPORTED,
        "wildcard": false,
        "unlistedMethods": "answered with JSON-RPC error -32601",
        "server": concat!("webfold/", env!("CARGO_PKG_VERSION")),
        "inPageFunctions": pw::surface(),
    })
}

/// The same report for the `webfold headless capabilities` CLI.
pub fn capabilities_json() -> String {
    serde_json::to_string_pretty(&capability_report()).unwrap_or_else(|_| "{}".to_string())
}
