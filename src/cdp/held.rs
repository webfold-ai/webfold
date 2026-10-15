//! Protocol decisions of the held CDP methods. Every decision here is a call into a `cdp_*`
//! kernel of `proof/extract_algebra.rs`, which `proof/MoliProofs.lean` proves equal to the
//! specification in `MoliSpec.HeldCdp`. The protocol code (`lifecycle.rs`, `target.rs`,
//! `emulation.rs`, `network.rs`, `cookies.rs`, the engine hooks) calls these wrappers; it does
//! not restate the decision.

use super::*;
use crate::html_extract::algebra;

/// The navigation event codes of `MoliSpec.HeldCdp.NavEvent`.
pub(super) mod nav {
    pub(in crate::cdp) const FRAME_STARTED_LOADING: u8 = 0;
    pub(in crate::cdp) const INIT: u8 = 1;
    pub(in crate::cdp) const CONTEXTS_CLEARED: u8 = 2;
    pub(in crate::cdp) const FRAME_NAVIGATED: u8 = 3;
    pub(in crate::cdp) const CONTEXT_CREATED: u8 = 4;
    pub(in crate::cdp) const COMMIT: u8 = 5;
    pub(in crate::cdp) const DOM_CONTENT_EVENT_FIRED: u8 = 6;
    pub(in crate::cdp) const DOM_CONTENT_LOADED: u8 = 7;
    pub(in crate::cdp) const LOAD_EVENT_FIRED: u8 = 8;
    pub(in crate::cdp) const LOAD: u8 = 9;
    pub(in crate::cdp) const FRAME_STOPPED_LOADING: u8 = 10;
    pub(in crate::cdp) const NETWORK_ALMOST_IDLE: u8 = 11;
    pub(in crate::cdp) const NETWORK_IDLE: u8 = 12;

    /// The `Page.lifecycleEvent` name of a lifecycle code.
    pub(in crate::cdp) fn lifecycle_name(code: u8) -> &'static str {
        match code {
            INIT => "init",
            COMMIT => "commit",
            DOM_CONTENT_LOADED => "DOMContentLoaded",
            LOAD => "load",
            NETWORK_ALMOST_IDLE => "networkAlmostIdle",
            _ => "networkIdle",
        }
    }
}

/// Which domains a page's flatten-mode session has enabled.
#[derive(Clone, Copy)]
pub(super) struct Delivery {
    pub(super) page: bool,
    pub(super) lifecycle: bool,
    pub(super) runtime: bool,
}

impl Delivery {
    /// Whether an event with this code is sent to the session (`cdp_nav_event_delivered`).
    pub(super) fn sends(self, code: u8) -> bool {
        algebra::cdp_nav_event_delivered(code, self.page, self.lifecycle, self.runtime)
    }
}

/// `Page.setLifecycleEventsEnabled(true)` re-sends these for the current document
/// (`cdp_lifecycle_replayed`), in code order.
pub(super) fn replayed_lifecycle_codes() -> impl Iterator<Item = u8> {
    (0u8..=12).filter(|c| algebra::cdp_lifecycle_replayed(*c))
}

/// Bound of a log or audit store (`MoliSpec.HeldCdp.storeCap`).
pub(super) const STORE_CAP: u32 = 1000;

/// A stream of protocol entries: the store keeps the last `STORE_CAP` entries, and an entry is
/// sent at once while the domain is enabled.
#[derive(Default)]
pub(super) struct Stream {
    pub(super) enabled: bool,
    pub(super) buffer: std::collections::VecDeque<Value>,
}

impl Stream {
    /// Enable the domain. Returns whether the stored entries are replayed now
    /// (`cdp_stream_enable_replays`: only when the domain was off).
    pub(super) fn enable(&mut self) -> bool {
        let replay = algebra::cdp_stream_enable_replays(self.enabled);
        self.enabled = true;
        replay
    }

    pub(super) fn disable(&mut self) {
        self.enabled = false;
    }

    /// Store `entry`, dropping the oldest entry first when the store is full
    /// (`cdp_stream_evicts`). Returns whether the entry is sent now.
    pub(super) fn add(&mut self, entry: Value) -> bool {
        if algebra::cdp_stream_evicts(self.buffer.len() as u32, STORE_CAP) {
            self.buffer.pop_front();
        }
        self.buffer.push_back(entry);
        self.enabled
    }
}

/// Whether a console-like or engine log source is a `Log.entryAdded` (`cdp_log_entry`).
pub(super) fn is_log_source(source: u8) -> bool {
    algebra::cdp_log_entry(source)
}

/// `Performance` counters, in the kernel's unsigned units (durations in microseconds). Each
/// counter moves only while the domain is enabled (`cdp_perf_counter_step`).
#[derive(Default)]
pub(super) struct Perf {
    pub(super) documents: u64,
    pub(super) frames: u64,
    pub(super) layout_count: u64,
    pub(super) recalc_style_count: u64,
    pub(super) layout_us: u64,
    pub(super) recalc_style_us: u64,
    pub(super) script_us: u64,
    pub(super) task_us: u64,
}

impl Perf {
    pub(super) fn bump(enabled: bool, acc: u64, inc: u64) -> u64 {
        algebra::cdp_perf_counter_step(enabled, acc, inc)
    }
}

/// The mixed-content status of a subresource request (`cdp_mixed_content`): `None` when the
/// request is not mixed, `Some(true)` when it is automatically upgraded, `Some(false)` when it
/// is blocked.
pub(super) fn mixed_content_status(
    client_secure: bool,
    url_trustworthy: bool,
    top_level: bool,
    upgradeable: bool,
    host_is_ip: bool,
) -> Option<bool> {
    match algebra::cdp_mixed_content(
        client_secure,
        url_trustworthy,
        top_level,
        upgradeable,
        host_is_ip,
    ) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// The cookie verdict (`cdp_cookie_verdict`): `0` store, `1` exclude a SameSite=None cookie
/// without Secure (an `ExcludeSameSiteNoneInsecure` issue), `2` exclude a Secure cookie from an
/// insecure origin (no issue).
pub(super) fn cookie_verdict(secure: bool, same_site_none: bool, origin_secure: bool) -> u8 {
    algebra::cdp_cookie_verdict(secure, same_site_none, origin_secure)
}

/// `Browser.setDownloadBehavior` parameter check (`cdp_download_params`): `Ok(())`, or the
/// error message for the -32602 refusal, checked in the kernel's order.
pub(super) fn check_download_params(
    behavior: u8,
    has_path: bool,
    context_known: bool,
) -> Result<(), &'static str> {
    match algebra::cdp_download_params(behavior, has_path, context_known) {
        0 => Ok(()),
        1 => Err("unknown browserContextId"),
        2 => Err("behavior must be one of deny, allow, allowAndName, default"),
        _ => Err("downloadPath is required for allow and allowAndName"),
    }
}

/// Whether a download writes a file, and under which name (`cdp_download_route`): `None` for a
/// cancel, `Some(false)` for the suggested name, `Some(true)` for the guid.
pub(super) fn download_route(behavior: u8) -> Option<bool> {
    match algebra::cdp_download_route(behavior) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// Whether a navigation response is a download, rather than a document
/// (`cdp_is_download`).
pub(super) fn is_download(
    attachment: bool,
    renderable: bool,
    download_attr: bool,
    attr_honoured: bool,
) -> bool {
    algebra::cdp_is_download(attachment, renderable, download_attr, attr_honoured)
}

/// The file name a download is written under (`MoliSpec.HeldCdp.finalName`): every unsafe
/// byte of `suggested` becomes `_`, and a name that is empty, `.` or `..` becomes `download`.
/// The result is one path component.
pub(super) fn download_file_name(suggested: &str) -> String {
    let sanitized: Vec<u8> = suggested
        .as_bytes()
        .iter()
        .map(|b| algebra::cdp_download_name_byte(*b))
        .collect();
    let first = sanitized.first().copied().unwrap_or(0);
    let second = sanitized.get(1).copied().unwrap_or(0);
    if algebra::cdp_download_name_fallback(sanitized.len() as u64, first, second) {
        return "download".to_string();
    }
    String::from_utf8_lossy(&sanitized).into_owned()
}

/// Download state for `Browser.downloadProgress` (`cdp_download_progress`): 0 in progress, 1
/// completed, 2 canceled.
pub(super) fn download_state(received: u64, total: u64, finished: bool, canceled: bool) -> u8 {
    algebra::cdp_download_progress(received, total, finished, canceled)
}

/// Whether a stored response may be selected (`cdp_cache_read_allowed`).
pub(super) fn cache_read_allowed(disabled: bool, proxied: bool, credentialed: bool) -> bool {
    algebra::cdp_cache_read_allowed(disabled, proxied, credentialed)
}

/// Whether a response may be stored (`cdp_cache_write_allowed`).
pub(super) fn cache_write_allowed(
    disabled: bool,
    proxied: bool,
    credentialed: bool,
    cacheable: bool,
) -> bool {
    algebra::cdp_cache_write_allowed(disabled, proxied, credentialed, cacheable)
}

/// The no-cache request headers to add (`cdp_cache_request_headers`): bit 0 for
/// `Pragma: no-cache`, bit 1 for `Cache-Control: no-cache`.
pub(super) fn no_cache_headers(disabled: bool, has_pragma: bool, has_cache_control: bool) -> u8 {
    algebra::cdp_cache_request_headers(disabled, has_pragma, has_cache_control)
}

/// Whether `document.hasFocus()` is true (`cdp_focus_effective`).
pub(super) fn focus_effective(system_focused: bool, emulated: bool) -> bool {
    algebra::cdp_focus_effective(system_focused, emulated)
}

/// The focus transition to dispatch (`cdp_focus_change`): 0 nothing, 1 focus, 2 blur.
pub(super) fn focus_change(
    was_system: bool,
    was_emulated: bool,
    now_system: bool,
    now_emulated: bool,
) -> u8 {
    algebra::cdp_focus_change(was_system, was_emulated, now_system, now_emulated)
}

/// Whether a target created with these settings starts paused (`cdp_target_start_paused`).
pub(super) fn start_paused(auto_attach: bool, wait_for_debugger: bool, new_target: bool) -> bool {
    algebra::cdp_target_start_paused(auto_attach, wait_for_debugger, new_target)
}

/// Whether `Runtime.runIfWaitingForDebugger` releases a held start (`cdp_debugger_release`).
pub(super) fn releases(paused: bool) -> bool {
    algebra::cdp_debugger_release(paused)
}

/// The host of an absolute URL, without scheme, port, path or IPv6 brackets.
pub(super) fn url_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host.trim_start_matches('[');
    let host = host.split(']').next().unwrap_or(host);
    if host.matches(':').count() > 1 {
        return host;
    }
    host.split(':').next().unwrap_or(host)
}

/// Loopback hosts count as trustworthy origins (`localhost`, `127.0.0.1`, `::1`).
pub(super) fn is_loopback(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1" || host == "::1"
}

/// Whether a page at `url` is a secure origin for the cookie rules: every origin but a plain
/// `http` one that is not loopback.
pub(super) fn origin_is_secure(url: &str) -> bool {
    !(url.starts_with("http://") && !is_loopback(url_host(url)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_order_is_code_order_and_names_are_chromes() {
        let names: Vec<&str> = (0u8..=12)
            .filter(|c| algebra::cdp_lifecycle_replayed(*c) || *c == nav::INIT || *c == nav::COMMIT)
            .map(nav::lifecycle_name)
            .collect();
        assert_eq!(
            names,
            [
                "init",
                "commit",
                "DOMContentLoaded",
                "load",
                "networkAlmostIdle",
                "networkIdle"
            ]
        );
        assert_eq!(
            replayed_lifecycle_codes().collect::<Vec<_>>(),
            vec![5, 7, 9, 11, 12]
        );
    }

    #[test]
    fn stream_keeps_a_bounded_store_and_replays_once_per_enabled_period() {
        let mut s = Stream::default();
        for i in 0..(STORE_CAP as u64 + 5) {
            assert!(!s.add(json!(i)), "a disabled stream sends nothing");
        }
        assert_eq!(s.buffer.len(), STORE_CAP as usize);
        assert_eq!(s.buffer.front(), Some(&json!(5)));
        assert!(s.enable(), "the first enable replays");
        assert!(!s.enable(), "enabling again does not replay");
        assert!(s.add(json!("live")));
        s.disable();
        assert!(s.enable(), "a new enabled period replays again");
    }

    #[test]
    fn download_names_are_one_safe_component() {
        assert_eq!(download_file_name("report.pdf"), "report.pdf");
        assert_eq!(
            download_file_name("a/b\\c:d*e?f\"g<h>i|j"),
            "a_b_c_d_e_f_g_h_i_j"
        );
        assert_eq!(download_file_name(""), "download");
        assert_eq!(download_file_name("."), "download");
        assert_eq!(download_file_name(".."), "download");
        assert_eq!(download_file_name("x\u{1}y"), "x_y");
        for name in ["../../etc", "a\u{7f}", "con\nfile"] {
            let out = download_file_name(name);
            assert!(!out.contains('/') && !out.contains('\\') && !out.contains('\n'));
        }
    }

    #[test]
    fn download_parameter_refusals_are_checked_in_order() {
        assert_eq!(
            check_download_params(3, false, false),
            Err("unknown browserContextId")
        );
        assert!(check_download_params(4, false, true).is_err());
        assert!(check_download_params(1, false, true).is_err());
        assert!(check_download_params(2, true, true).is_ok());
        assert_eq!(download_route(0), None);
        assert_eq!(download_route(3), None);
        assert_eq!(download_route(1), Some(false));
        assert_eq!(download_route(2), Some(true));
    }

    #[test]
    fn samesite_none_and_secure_from_insecure_origin_are_excluded() {
        assert_eq!(cookie_verdict(false, true, false), 1);
        assert_eq!(cookie_verdict(true, true, false), 2);
        assert_eq!(cookie_verdict(true, true, true), 0);
        assert_eq!(cookie_verdict(false, false, true), 0);
    }

    #[test]
    fn mixed_content_only_for_insecure_subresources_of_secure_pages() {
        assert_eq!(mixed_content_status(false, false, false, true, false), None);
        assert_eq!(mixed_content_status(true, true, false, true, false), None);
        assert_eq!(mixed_content_status(true, false, true, true, false), None);
        assert_eq!(
            mixed_content_status(true, false, false, true, false),
            Some(true)
        );
        assert_eq!(
            mixed_content_status(true, false, false, true, true),
            Some(false)
        );
        assert_eq!(
            mixed_content_status(true, false, false, false, false),
            Some(false)
        );
    }
}
