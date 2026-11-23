//! Per-connection CDP session state.

use super::*;

/// One WebSocket connection's state. Page-scoped commands select their page from the request's
/// `sessionId` (`WFS-<target id>`); `target_id` is the page the command being handled addresses.
pub(super) struct Session {
    pub(super) engine: Arc<Mutex<Engine>>,
    pub(super) target_id: Option<String>,
    /// The tab session the current command arrived on (`WFS-tab-<page>`), if any.
    pub(super) via_tab: Option<String>,
    pub(super) enabled_domains: apeiron::map::hashtrinity::Table<String, bool>,
    pub(super) next_node_id: AtomicU64,
    pub(super) nodes: NodeRegistry,
    /// `DOM.performSearch` results by search id.
    pub(super) searches: std::collections::HashMap<String, Vec<(u64, NodeRef)>>,
    pub(super) event_tx: mpsc::UnboundedSender<Value>,
    pub(super) auto_attach: bool,
    /// Browser-level auto-attach whose filter excludes `page` targets: each new target is announced
    /// as its `tab` (`tab-<id>`, session `WFS-tab-<id>`) and its page is attached under that tab.
    pub(super) auto_attach_tabs: bool,
    /// `Target.setAutoAttach` `waitForDebuggerOnStart`: new targets start paused.
    pub(super) wait_for_debugger: bool,
    pub(super) attached: apeiron::map::hashtrinity::Table<String, bool>,
    pub(super) isolated_worlds: Vec<String>,
    pub(super) navigation_gate: Arc<Semaphore>,
    /// Held from `net_begin` to `net_end`: the engine lends one connection's network context at a time.
    pub(super) net_slot: Option<tokio::sync::OwnedMutexGuard<()>>,
    /// The default browser context's cookies, shared by every connection to the server (Chrome has one default
    /// context per browser, whoever is connected) and, when the server has a profile, kept in it.
    pub(super) shared: Option<Arc<SharedDefault>>,
    /// The shared jar as this connection last saw it: the base its own changes are measured against.
    pub(super) shared_base: CookieJar,
    pub(super) shared_gen: u64,
    /// Coordinates of the most recent `Input.dispatchMouseEvent` mousePressed — paired
    /// with the next matching mouseReleased to translate `page.mouse.click(...)` into
    /// webfold's native link-navigation path. `last_click_button` is `"left"` only on
    /// a real left-button press so right/middle clicks are still silent no-ops.
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub(super) last_click_x: Option<i64>,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub(super) last_click_y: Option<i64>,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub(super) last_click_button: String,
    /// Per-page protocol state, keyed by engine page id.
    pub(super) pages: std::collections::HashMap<u64, PageState>,
    /// The target `Page.bringToFront` / `Target.activateTarget` last selected.
    pub(super) active_target: Option<String>,
    /// Browser contexts of this connection; `"default"` always exists.
    pub(super) contexts: std::collections::HashMap<String, BrowserContext>,
    /// Which context each page belongs to (absent = `"default"`).
    pub(super) target_context: std::collections::HashMap<u64, String>,
    /// Navigations held at `Fetch.requestPaused`, by Fetch request id.
    pub(super) paused: std::collections::HashMap<String, PausedNav>,
    pub(super) last_paused: Option<String>,
    /// Page targets of this connection, in creation order.
    pub(super) targets: std::collections::BTreeMap<u64, TargetMeta>,
    pub(super) discover: bool,
    /// Sessions the client detached; commands on them fail.
    pub(super) detached: std::collections::HashSet<String>,
    pub(super) windows: std::collections::HashMap<u64, WindowBounds>,
    pub(super) context_seq: u64,
    /// `Browser.close` was handled: the connection ends after the response.
    pub(super) closing: bool,
    /// Set by a handler that will answer later: `handle_message` sends no response now.
    pub(super) defer_response: bool,
    /// Set by a handler whose awaited promise waits on the client: `handle_message` parks the reply here.
    pub(super) defer_await: Option<PendingAwait>,
    /// Replies parked until their promise settles.
    pub(super) awaits: Vec<PendingAwait>,
    /// The command being handled (method, params), kept so a call that stops at a dialog can run again.
    pub(super) current_call: Option<(String, Value)>,
    /// `Target.attachToBrowserTarget` was used: browser-scoped events are repeated on its session.
    pub(super) browser_attached: bool,
    /// `IO` streams: handle -> (bytes, read position).
    pub(super) streams: std::collections::HashMap<String, (Vec<u8>, usize)>,
    /// Some page has timers or jobs that should run while the client is idle.
    pub(super) tick_wanted: bool,
    /// URLs `window.open` asked for: new pages opened once the command that asked has finished.
    pub(super) pending_opens: Vec<String>,
    /// The `sessionId` of the command being handled (events about its effects go back on it).
    pub(super) caller_session: Option<String>,
    /// Further sessions the client attached to a page that already had one (`Target.attachToTarget` again).
    pub(super) extra_sessions: std::collections::HashSet<String>,
    /// Page sessions a command has arrived on: an attach announced to a client that never used it is not a second client.
    /// `Tracing.start`: what has been recorded.
    pub(super) trace: Option<Trace>,
    /// The `Debugger` domain: scripts seen, breakpoints set.
    pub(super) debugger: super::debugger::DebuggerState,
    pub(super) used_sessions: std::collections::HashSet<String>,
    /// Frame page id → the top-level page whose session announces the frame.
    pub(super) frame_roots: std::collections::HashMap<String, String>,
    /// The command now running is the replay of one that stopped at a dialog.
    pub(super) replaying: bool,
}

/// A `Runtime.callFunctionOn` / `evaluate` with `awaitPromise` whose promise is held up by a paused request.
pub(super) struct PendingAwait {
    pub page: u64,
    pub object_id: String,
    pub by_value: bool,
    pub reply: Option<(Value, Option<String>)>,
    /// Set when the call stopped at a dialog: the command to run again once it is answered.
    pub replay: Option<(String, Value)>,
}

/// The default browser context's cookies as one server-wide jar: `(generation, jar)`, plus the profile that persists it.
pub(crate) struct SharedDefault {
    pub(super) jar: std::sync::Mutex<(u64, CookieJar)>,
    pub(super) profile: Option<Arc<crate::profile::Profile>>,
}

impl SharedDefault {
    /// A shared default context, starting from the profile's cookies when there is one.
    pub(crate) fn new(profile: Option<Arc<crate::profile::Profile>>) -> Arc<Self> {
        let mut jar = CookieJar::default();
        if let Some(p) = &profile {
            for c in p.cookies() {
                if let Ok(c) = super::cookies::cookie_from_param(&c) {
                    jar.set(c);
                }
            }
        }
        Arc::new(Self {
            jar: std::sync::Mutex::new((0, jar)),
            profile,
        })
    }
}

/// State shared by every page of one browser context.
#[derive(Default)]
pub(super) struct BrowserContext {
    pub(super) cookies: CookieJar,
    /// origin -> granted permission names
    pub(super) permissions: std::collections::HashMap<String, Vec<String>>,
    /// `Browser.setDownloadBehavior` of this context; `None` until it is set.
    pub(super) download: Option<DownloadBehavior>,
    /// Responses page requests of this context may reuse from the cache (`subrequest::SubresourceCache`).
    pub(super) subresource_cache: std::sync::Arc<std::sync::Mutex<crate::cdp::SubresourceCache>>,
}

/// The download behavior of a context: `name` is the behavior as the client sent it, `path` the
/// `downloadPath`, and `events` whether `Browser.downloadWillBegin` and `downloadProgress` are
/// sent (`eventsEnabled`, default false).
#[derive(Clone)]
pub(super) struct DownloadBehavior {
    pub(super) name: String,
    pub(super) path: String,
    pub(super) events: bool,
}

/// A DOM node a `nodeId` / `backendNodeId` / `objectId` can name.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum NodeRef {
    Document,
    Element(usize),
    Text(usize),
}

/// A trace in progress.
pub(crate) struct Trace {
    pub events: Vec<Value>,
    pub started: std::time::Instant,
    /// `transferMode: ReturnAsStream`.
    pub stream: bool,
}

/// Stable ids for DOM nodes: asking twice for the same node of the same page yields the same id,
/// which is both its `nodeId` and its `backendNodeId`.
#[derive(Default)]
pub(super) struct NodeRegistry {
    next: u64,
    by_id: std::collections::HashMap<u64, (u64, NodeRef)>,
    by_ref: std::collections::HashMap<(u64, NodeRef), u64>,
    /// Nodes whose children the client has been told about (`getDocument`, `requestChildNodes`, `setChildNodes`).
    pub(super) pushed: std::collections::HashSet<u64>,
}

impl NodeRegistry {
    /// The id of `node` if a client has been given one.
    pub(super) fn known(&self, page: u64, node: NodeRef) -> Option<u64> {
        self.by_ref.get(&(page, node)).copied()
    }

    pub(super) fn id_for(&mut self, page: u64, node: NodeRef) -> u64 {
        if let Some(id) = self.by_ref.get(&(page, node)) {
            return *id;
        }
        self.next += 1;
        self.by_id.insert(self.next, (page, node));
        self.by_ref.insert((page, node), self.next);
        self.next
    }

    pub(super) fn resolve(&self, id: u64) -> Option<(u64, NodeRef)> {
        self.by_id.get(&id).copied()
    }

    /// Forget every id of `page` (its document was replaced).
    pub(super) fn forget_page(&mut self, page: u64) {
        self.by_id.retain(|_, (p, _)| *p != page);
        self.by_ref.retain(|(p, _), _| *p != page);
        let live = &self.by_id;
        self.pushed.retain(|id| live.contains_key(id));
    }
}

/// Protocol-level state of one page (target): lifecycle bookkeeping, scripts that run before
/// every document, bindings, open dialog, live execution contexts.
#[derive(Default)]
pub(super) struct PageState {
    pub(super) lifecycle_enabled: bool,
    /// Domain enables of this page's flatten-mode session. An event is sent only while its
    /// domain is enabled (`held::Delivery`); another page's enables never apply here.
    pub(super) page_enabled: bool,
    pub(super) runtime_enabled: bool,
    /// `Log.enable`: the page's log store, streamed while enabled.
    pub(super) log: super::held::Stream,
    /// `Audits.enable`: the issue store.
    pub(super) audits: super::held::Stream,
    pub(super) performance_enabled: bool,
    pub(super) perf: super::held::Perf,
    /// `Network.setCacheDisabled`.
    pub(super) cache_disabled: bool,
    /// `Emulation.setFocusEmulationEnabled`.
    pub(super) focus_emulated: bool,
    /// The url of a target created with `waitForDebuggerOnStart`, held until released by
    /// `Runtime.runIfWaitingForDebugger`.
    pub(super) held_start: Option<String>,
    /// Documents loaded so far (a new document or replaced content), and the one whose
    /// subresources were audited for mixed content.
    pub(super) document_seq: u64,
    /// Data bindings `Runtime.evaluate` left in the page's global scope, for the next evaluation in the same document.
    pub(super) eval_globals: Vec<(String, pw::Js)>,
    /// Sources `Runtime.compileScript` kept, by position (`wf-script-N`).
    pub(super) compiled_scripts: Vec<String>,
    pub(super) audited_document: u64,
    pub(super) loader_seq: u64,
    /// The loader of the latest navigation, which may still be pending (paused at
    /// `Fetch.requestPaused`, or ending as a download or a failure).
    pub(super) loader_id: String,
    /// The loader of the document the page has committed, whose lifecycle events it reached.
    pub(super) committed_loader: String,
    /// Navigations of this page that ended as a download (`domains::finish_download`).
    pub(super) downloads: u64,
    /// `(identifier, source)` in registration order.
    pub(super) init_scripts: Vec<(String, String)>,
    pub(super) next_script_id: u64,
    pub(super) intercept_file_chooser: bool,
    /// How many engine console lines have already been announced as `consoleAPICalled`.
    pub(super) console_seen: usize,
    pub(super) open_dialog: Option<crate::engine::DialogRequest>,
    /// Live execution contexts of this page: `(id, unique id, world name)`; the main world is
    /// named `""`.
    pub(super) contexts: Vec<(u64, String, String)>,
    pub(super) main_context: Option<u64>,
    /// A child frame whose attachment has been announced.
    pub(super) frame_attached: bool,
    pub(super) exception_seq: u64,
    /// Scroll offset of the viewport in page (CSS pixel) coordinates.
    pub(super) scroll_x: i64,
    pub(super) scroll_y: i64,
    /// Files chosen with `DOM.setFileInputFiles`, by element index.
    pub(super) input_files: std::collections::HashMap<usize, Vec<String>>,
    /// Emulated viewport size (`0` = the default viewport).
    pub(super) viewport_width: i64,
    pub(super) viewport_height: i64,
    /// Pointer and keyboard state.
    pub(super) mouse_x: f64,
    pub(super) mouse_y: f64,
    pub(super) mouse_buttons: i64,
    pub(super) hover: Option<usize>,
    pub(super) press_target: Option<usize>,
    /// Element whose whole value is selected (Ctrl+A, `selectText`): typing replaces it.
    pub(super) selected_all: Option<usize>,
    /// The last `keydown` had its default action cancelled, so the `char` that follows does nothing.
    pub(super) keydown_prevented: bool,
    /// `(element, value before the first edit)`: a `change` event fires on commit if it differs.
    pub(super) change_baseline: Option<(usize, String)>,
    pub(super) touch_start: Option<(f64, f64)>,
    pub(super) net: NetState,
    pub(super) emu: EmuState,
    /// `CSS.forcePseudoState`, by element index (cleared when the document is replaced).
    pub(super) forced_pseudo: std::collections::HashMap<usize, crate::css::StateSet>,
}

impl Session {
    #[allow(dead_code)]
    pub(super) fn new(engine: Arc<Mutex<Engine>>, event_tx: mpsc::UnboundedSender<Value>) -> Self {
        Self::with_gate(engine, event_tx, Arc::new(Semaphore::new(8)))
    }

    /// Join the server's shared default context: its cookies are loaded now, and this connection's changes to them are
    /// published by [`Self::push_shared`].
    pub(super) fn attach_shared(&mut self, shared: Arc<SharedDefault>) {
        self.shared = Some(shared);
        self.shared_gen = u64::MAX;
        self.pull_shared();
    }

    /// Take the shared jar if another connection (or an earlier call) changed it since this one looked.
    pub(super) fn pull_shared(&mut self) {
        let Some(shared) = &self.shared else { return };
        let Ok(g) = shared.jar.lock() else { return };
        if g.0 == self.shared_gen {
            return;
        }
        if let Some(ctx) = self.contexts.get_mut("default") {
            // keep what this connection changed since it last looked, on top of what the others did
            let mut merged = g.1.clone();
            if self.shared_gen != u64::MAX {
                merged.apply_delta(&self.shared_base, &ctx.cookies);
            }
            ctx.cookies = merged;
        }
        self.shared_base = g.1.clone();
        self.shared_gen = g.0;
    }

    /// Publish this connection's changes to the default context: merged into the shared jar, and written to the
    /// profile (cookies and the engine's `localStorage`) when there is one.
    pub(super) async fn push_shared(&mut self) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        if let Some(profile) = &shared.profile {
            let workers = self.engine.lock().await.service_worker_snapshot();
            if workers != profile.service_workers() {
                if let Err(e) = profile.store_service_workers(workers) {
                    eprintln!("profile: {e}");
                }
            }
            let storage = self.engine.lock().await.local_storage_snapshot();
            if storage != profile.local_storage() {
                if let Err(e) = profile.store_local_storage(storage) {
                    eprintln!("profile: {e}");
                }
            }
        }
        let Some(ctx) = self.contexts.get_mut("default") else {
            return;
        };
        if ctx.cookies == self.shared_base {
            return;
        }
        let Ok(mut g) = shared.jar.lock() else { return };
        let mine = ctx.cookies.clone();
        g.1.apply_delta(&self.shared_base, &mine);
        g.0 += 1;
        ctx.cookies = g.1.clone();
        self.shared_base = g.1.clone();
        self.shared_gen = g.0;
        if let Some(profile) = &shared.profile {
            let cookies =
                g.1.all()
                    .iter()
                    .map(super::cookies::Cookie::to_json)
                    .collect();
            if let Err(e) = profile.store(cookies) {
                eprintln!("profile: {e}");
            }
        }
    }

    pub(super) fn with_gate(
        engine: Arc<Mutex<Engine>>,
        event_tx: mpsc::UnboundedSender<Value>,
        navigation_gate: Arc<Semaphore>,
    ) -> Self {
        // A session speaks for the CDP server, whose interpreter runs the pages' scripts.
        if let Ok(mut e) = engine.try_lock() {
            e.set_defer_callbacks(true);
        }
        Self {
            engine,
            via_tab: None,
            target_id: None,
            enabled_domains: apeiron::map::hashtrinity::Table::new(),
            next_node_id: AtomicU64::new(1),
            nodes: NodeRegistry::default(),
            searches: std::collections::HashMap::new(),
            event_tx,
            auto_attach: false,
            auto_attach_tabs: false,
            wait_for_debugger: false,
            attached: apeiron::map::hashtrinity::Table::new(),
            isolated_worlds: Vec::new(),
            navigation_gate,
            net_slot: None,
            shared: None,
            shared_base: CookieJar::default(),
            shared_gen: 0,
            last_click_x: None,
            last_click_y: None,
            last_click_button: String::new(),
            pages: std::collections::HashMap::new(),
            active_target: None,
            contexts: std::collections::HashMap::from([(
                "default".to_string(),
                BrowserContext::default(),
            )]),
            target_context: std::collections::HashMap::new(),
            paused: std::collections::HashMap::new(),
            last_paused: None,
            defer_response: false,
            defer_await: None,
            awaits: Vec::new(),
            current_call: None,
            browser_attached: false,
            streams: std::collections::HashMap::new(),
            tick_wanted: false,
            pending_opens: Vec::new(),
            caller_session: None,
            extra_sessions: std::collections::HashSet::new(),
            trace: None,
            debugger: Default::default(),
            used_sessions: std::collections::HashSet::new(),
            frame_roots: std::collections::HashMap::new(),
            replaying: false,
            targets: std::collections::BTreeMap::new(),
            discover: false,
            detached: std::collections::HashSet::new(),
            windows: std::collections::HashMap::new(),
            context_seq: 0,
            closing: false,
        }
    }

    /// The browser context page `id` belongs to.
    pub(super) fn context_of(&self, id: u64) -> String {
        self.target_context
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "default".to_string())
    }

    /// The protocol state of page `id`, created on first use.
    pub(super) fn page_state(&mut self, id: u64) -> &mut PageState {
        self.pages.entry(id).or_default()
    }

    pub(super) async fn acquire_navigation(
        &self,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, (i64, String)> {
        timeout(
            Duration::from_millis(1_500),
            self.navigation_gate.clone().acquire_owned(),
        )
        .await
        .map_err(|_| {
            (
                -32005,
                "navigation queue full; retry after backoff".to_string(),
            )
        })?
        .map_err(|_| (-32005, "navigation gate closed".to_string()))
    }

    pub(super) fn next_node_id(&self) -> u64 {
        self.next_node_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Emit a `Target.*` event on the flatten-mode session `parent` (the session whose auto-attach raised it).
    pub(super) fn emit_event_in(&self, parent: Option<&str>, method: &str, params: Value) {
        let mut msg = serde_json::Map::new();
        msg.insert("method".to_string(), Value::String(method.to_string()));
        msg.insert("params".to_string(), params);
        if let Some(p) = parent {
            msg.insert("sessionId".to_string(), Value::String(p.to_string()));
        }
        let _ = self.event_tx.send(Value::Object(msg));
    }

    /// A browser-scoped event: sent on the root connection and, when the client attached to the browser target, on that
    /// session too.
    pub(super) fn emit_browser_event(&self, method: &str, params: Value) {
        self.emit_event_for(None, method, params.clone());
        if self.browser_attached {
            self.emit_event_in(Some(super::extras::BROWSER_SESSION), method, params);
        }
    }

    pub(super) fn emit_event(&self, method: &str, params: Value) {
        self.emit_event_for(self.target_id.as_deref(), method, params);
    }

    /// Emit an event on `target`'s flatten-mode session. Browser-scoped `Target.*` and
    /// `Browser.*` events carry no `sessionId`.
    pub(super) fn emit_event_for(&self, target: Option<&str>, method: &str, params: Value) {
        let mut msg = serde_json::Map::new();
        msg.insert("method".to_string(), Value::String(method.to_string()));
        msg.insert("params".to_string(), params);
        // Flatten mode: page-scoped events must carry the page sessionId so the
        // client routes them to the CRPage.
        if !method.starts_with("Target.") && !method.starts_with("Browser.") {
            if let Some(tid) = target {
                let tid = self.frame_roots.get(tid).map_or(tid, String::as_str);
                msg.insert("sessionId".to_string(), Value::String(session_id_for(tid)));
            }
        }
        let _ = self.event_tx.send(Value::Object(msg));
    }
}

/// The page a flatten-mode `sessionId` addresses: `WFS-<id>` or a bare numeric target id.
pub(super) fn target_of_session_id(session_id: &str) -> Option<String> {
    let raw = session_id.strip_prefix("WFS-").unwrap_or(session_id);
    let raw = raw.strip_prefix("tab-").unwrap_or(raw);
    // an extra session on the same page (`WFS-<page>-x<n>`) addresses that page
    let raw = raw.split_once("-x").map_or(raw, |(page, _)| page);
    (!raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit())).then(|| raw.to_string())
}

pub(super) fn session_id_for(target_id: &str) -> String {
    format!("WFS-{target_id}")
}

pub(super) fn target_id(session: &Session) -> Result<u64, (i64, String)> {
    session
        .target_id
        .as_deref()
        .ok_or((-32000, "no target".to_string()))?
        .parse::<u64>()
        .map_err(|_| (-32000, "bad targetId".to_string()))
}

/// JSON-RPC "method not found" (-32601) for a CDP method outside webfold's compatible
/// subset. Honest signal to the client that the method is unsupported, rather than a
/// generic server error (-32000) or misleading empty data.
pub(super) fn unsupported(method: &str) -> (i64, String) {
    (
        -32601,
        format!("{method} is not supported by webfold's CDP subset"),
    )
}

pub(super) fn empty() -> Value {
    Value::Object(serde_json::Map::new())
}
