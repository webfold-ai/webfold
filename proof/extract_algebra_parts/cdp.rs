// Kernel fragment `cdp` of proof/extract_algebra.rs: included by `include!` so the
// kernels stay in the `algebra` module with unchanged paths (Charon names, WebfoldMath.lean).
/// CDP navigation event delivery (`MoliSpec.HeldCdp.deliveredCode`). Event codes: 0
/// frameStartedLoading, 1 lifecycle init, 2 Runtime.executionContextsCleared, 3 frameNavigated,
/// 4 Runtime.executionContextCreated, 5 commit, 6 domContentEventFired, 7 DOMContentLoaded,
/// 8 loadEventFired, 9 load, 10 frameStoppedLoading, 11 networkAlmostIdle, 12 networkIdle.
/// Page events need `Page.enable`, lifecycle events need it and `setLifecycleEventsEnabled`,
/// Runtime events need `Runtime.enable`. Any other code is never delivered.
pub fn cdp_nav_event_delivered(event: u8, page: bool, lifecycle: bool, runtime: bool) -> bool {
    if event == 0 || event == 3 || event == 6 || event == 8 || event == 10 {
        page
    } else if event == 1 || event == 5 || event == 7 || event == 9 || event == 11 || event == 12 {
        page && lifecycle
    } else if event == 2 || event == 4 {
        runtime
    } else {
        false
    }
}

/// Lifecycle events replayed by `Page.setLifecycleEventsEnabled(true)`
/// (`MoliSpec.HeldCdp.replayedCode`): commit, DOMContentLoaded, load, networkAlmostIdle,
/// networkIdle. `init` is never replayed.
pub fn cdp_lifecycle_replayed(event: u8) -> bool {
    event == 5 || event == 7 || event == 9 || event == 11 || event == 12
}

/// A target is created paused when it auto-attaches, waits for the debugger and is new
/// (`MoliSpec.HeldCdp.startPaused`).
pub fn cdp_target_start_paused(
    auto_attach: bool,
    wait_for_debugger: bool,
    new_target: bool,
) -> bool {
    auto_attach && wait_for_debugger && new_target
}

/// `Runtime.runIfWaitingForDebugger` releases a held start (`MoliSpec.HeldCdp.releases`).
pub fn cdp_debugger_release(paused: bool) -> bool {
    paused
}

/// `document.hasFocus()` is system focus or focus emulation (`MoliSpec.HeldCdp.effective`).
pub fn cdp_focus_effective(system_focused: bool, emulated: bool) -> bool {
    system_focused || emulated
}

/// The focus transition: 0 nothing, 1 window and element focus, 2 window and element blur.
/// Nonzero exactly when the effective focus changes (`MoliSpec.HeldCdp.focusChange`).
pub fn cdp_focus_change(
    was_system: bool,
    was_emulated: bool,
    now_system: bool,
    now_emulated: bool,
) -> u8 {
    let was = was_system || was_emulated;
    let now = now_system || now_emulated;
    if was == now {
        0
    } else if now {
        1
    } else {
        2
    }
}

/// `Browser.setDownloadBehavior` parameter check (`MoliSpec.HeldCdp.paramsCode`): 0 accept,
/// 1 unknown browser context, 2 behavior outside deny(0)/allow(1)/allowAndName(2)/default(3),
/// 3 downloadPath required by allow and allowAndName.
pub fn cdp_download_params(behavior: u8, has_path: bool, context_known: bool) -> u8 {
    if !context_known {
        1
    } else if behavior > 3 {
        2
    } else if (behavior == 1 || behavior == 2) && !has_path {
        3
    } else {
        0
    }
}

/// Where a download is routed (`MoliSpec.HeldCdp.routeCode`): 0 cancel (deny, default and an
/// unknown behavior), 1 save under the suggested name (allow), 2 save under the guid
/// (allowAndName).
pub fn cdp_download_route(behavior: u8) -> u8 {
    if behavior == 1 {
        1
    } else if behavior == 2 {
        2
    } else {
        0
    }
}

/// Whether a response is a download (`MoliSpec.HeldCdp.isDownload`): an attachment, a
/// non-renderable type, or a `download` attribute the page honours.
pub fn cdp_is_download(
    attachment: bool,
    renderable: bool,
    download_attr: bool,
    attr_honoured: bool,
) -> bool {
    attachment || !renderable || (download_attr && attr_honoured)
}

/// A byte of a suggested download name after sanitizing (`MoliSpec.HeldCdp.nameByte`): control
/// bytes and `/ \ : * ? " < > |` become `_` (95).
pub fn cdp_download_name_byte(b: u8) -> u8 {
    if b < 32
        || b == 127
        || b == 47
        || b == 92
        || b == 58
        || b == 42
        || b == 63
        || b == 34
        || b == 60
        || b == 62
        || b == 124
    {
        95
    } else {
        b
    }
}

/// Whether the sanitized name falls back to `download` (`MoliSpec.HeldCdp.fallback`): it is
/// empty, `.` or `..`. `first` and `second` are 0 past the end of the name.
pub fn cdp_download_name_fallback(len: u64, first: u8, second: u8) -> bool {
    if len == 0 {
        true
    } else if len == 1 {
        first == 46
    } else if len == 2 {
        first == 46 && second == 46
    } else {
        false
    }
}

/// Download progress (`MoliSpec.HeldCdp.progressCode`): 0 in progress, 1 completed (finished,
/// not canceled, and the body is whole), 2 canceled (a canceled or short body).
pub fn cdp_download_progress(received: u64, total: u64, finished: bool, canceled: bool) -> u8 {
    if canceled {
        2
    } else if !finished {
        0
    } else if total == 0 || received == total {
        1
    } else {
        2
    }
}

/// Whether a stored response may be selected (`MoliSpec.HeldCdp.readAllowed`): never with the
/// cache disabled, nor for a proxied or credentialed request.
pub fn cdp_cache_read_allowed(disabled: bool, proxied: bool, credentialed: bool) -> bool {
    !disabled && !proxied && !credentialed
}

/// Whether a response may be stored (`MoliSpec.HeldCdp.writeAllowed`). The disabled flag does
/// not take part: the Fetch `reload` mode still stores.
pub fn cdp_cache_write_allowed(
    _disabled: bool,
    proxied: bool,
    credentialed: bool,
    cacheable: bool,
) -> bool {
    !proxied && !credentialed && cacheable
}

/// Request headers added with the cache disabled (`MoliSpec.HeldCdp.noCacheHeaders`): bit 0
/// adds `Pragma: no-cache`, bit 1 adds `Cache-Control: no-cache`, each only when absent.
pub fn cdp_cache_request_headers(disabled: bool, has_pragma: bool, has_cache_control: bool) -> u8 {
    if !disabled {
        0
    } else {
        let pragma = if has_pragma { 0 } else { 1 };
        let cache_control = if has_cache_control { 0 } else { 2 };
        pragma + cache_control
    }
}

/// One performance counter update (`MoliSpec.HeldCdp.counterStep`): a saturating add while
/// enabled, unchanged while disabled. The room `2^64 - 1 - inc` never underflows.
pub fn cdp_perf_counter_step(enabled: bool, acc: u64, inc: u64) -> u64 {
    if !enabled {
        acc
    } else if acc <= 18446744073709551615 - inc {
        acc + inc
    } else {
        18446744073709551615
    }
}

/// Whether `Log.enable` or `Audits.enable` replays the page store
/// (`MoliSpec.HeldCdp.enableReplays`): only when the domain was off.
pub fn cdp_stream_enable_replays(was_enabled: bool) -> bool {
    !was_enabled
}

/// Whether a full store drops its oldest entry before a push (`MoliSpec.HeldCdp.evicts`).
pub fn cdp_stream_evicts(len: u32, cap: u32) -> bool {
    cap <= len
}

/// Whether a stored entry is a `Log.entryAdded` (`MoliSpec.HeldCdp.logEntryCode`): the CDP
/// LogEntry sources 0 through 12. Console API calls (13) and uncaught exceptions (14) are
/// reported by `Runtime` events, never by `Log`.
pub fn cdp_log_entry(source: u8) -> bool {
    source <= 12
}

/// Mixed-content status (`MoliSpec.HeldCdp.mixedStatus`): 0 not mixed, 1 automatically
/// upgraded (an upgradeable request to a host name), 2 blocked. An `Audits` MixedContentIssue
/// is sent exactly when the status is nonzero.
pub fn cdp_mixed_content(
    client_secure: bool,
    url_trustworthy: bool,
    top_level: bool,
    upgradeable: bool,
    host_is_ip: bool,
) -> u8 {
    if client_secure && !url_trustworthy && !top_level {
        if upgradeable && !host_is_ip {
            1
        } else {
            2
        }
    } else {
        0
    }
}

/// Cookie verdict (`MoliSpec.HeldCdp.cookieVerdict`): 0 store; 1 exclude a SameSite=None cookie
/// without Secure (reported as ExcludeSameSiteNoneInsecure); 2 exclude a Secure cookie from an
/// insecure origin (no issue).
pub fn cdp_cookie_verdict(secure: bool, same_site_none: bool, origin_secure: bool) -> u8 {
    if secure && !origin_secure {
        2
    } else if same_site_none && !secure {
        1
    } else {
        0
    }
}
