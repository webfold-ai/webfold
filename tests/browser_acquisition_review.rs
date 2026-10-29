#![cfg(feature = "native")]
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use webfold::acquisition::browser::{acquire, BrowserOptions, BrowserState};

struct Fixture {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Fixture {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let observed = requests.clone();
        let task = tokio::spawn(async move {
            let mut tasks = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    incoming=listener.accept()=>{
                        let (mut socket,_) = incoming.unwrap();let observed=observed.clone();
                        tasks.spawn(async move {
                            let mut request=Vec::new();let mut byte=[0u8;1];observed.lock().unwrap().push("fixture accepted TCP".into());
                            while request.len()<16384 && !request.ends_with(b"\r\n\r\n") {
                                if socket.read(&mut byte).await.unwrap_or(0)==0{return;}request.push(byte[0]);
                            }
                            let text=String::from_utf8_lossy(&request);
                            let path=text.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("/").to_string();
                            observed.lock().unwrap().push(path.clone());
                            let (status,mime,body,extra)=match path.as_str(){
                                "/article"=>(200,"text/html",r#"<!doctype html><title>Fixture article</title>
<style>.not-visible{display:none} .transparent{opacity:0}</style>
<div style="visibility:hidden">HIDDEN PARENT TEXT<span style="visibility:visible">Visible descendant text</span></div><div hidden style="display:block">CSS overridden hidden text</div><p>This site is protected by reCAPTCHA and its privacy policy applies.</p><nav>Site navigation</nav><main id="app"></main><div class="not-visible">CSS HIDDEN SENTINEL</div>
<iframe src="/frame"></iframe><iframe style="display:none" src="/hidden-frame"></iframe>
<script type="module" src="/app.mjs"></script>"#.to_string(),""),
                                "/app.mjs"=>(200,"text/javascript",r#"import {paragraph} from '/dependency.mjs';
                setTimeout(()=>{document.querySelector('#app').innerHTML='<article><h1>Rendered article</h1><p>'+paragraph+'</p><pre><code>line one\n  line two\n</code></pre><div class="transparent">OPACITY SENTINEL</div><form><p>Public catalogue description</p><input value="PRIVATE INPUT SENTINEL"></form></article>';},120);"#.to_string(),""),
                                "/dependency.mjs"=>(200,"text/javascript","export const paragraph='External module supplies the requested body.';".to_string(),""),
                                "/frame"=>(200,"text/html","<!doctype html><main id='frame'></main><script type='module' src='/frame.mjs'></script>".to_string(),""),
                                "/frame.mjs"=>(200,"text/javascript","document.querySelector('#frame').innerHTML='<article><h2>Frame documentation</h2><p>timeChange min_time max_time</p></article>';".to_string(),""),
                                "/hidden-frame"=>(404,"text/html","<p>HIDDEN FRAME SENTINEL</p>".to_string(),""),
                                "/link-labels"=>(200,"text/html",r#"<!doctype html><nav>Outside navigation</nav><main id="labels"><h1>Public document listing</h1><a href="/requested-document"><input type="button" value="Download &amp; read &lt;full&gt; document"></a><a href="/datasets/il/il2026"><button type="button"><strong>FY 2026 Income Limits</strong><span style="display:none">HIDDEN BUTTON CHILD SENTINEL</span><span aria-hidden="TRUE">ARIA BUTTON CHILD SENTINEL</span></button></a><a href="/requested-document"><button type="submit">SUBMIT BUTTON SENTINEL</button></a><form><a href="/requested-document"><button type="button">PRIVATE FORM CHILD BUTTON SENTINEL</button></a></form><a href="/requested-document"><button type="button" aria-hidden="TRUE">ARIA BUTTON CONTROL SENTINEL</button></a><a href="/requested-document"><input type="text" value="PRIVATE TEXT INPUT SENTINEL"></a><a href="/requested-document"><input type="password" value="PRIVATE PASSWORD SENTINEL"></a><a href="/requested-document"><input type="hidden" value="PRIVATE HIDDEN SENTINEL"></a><form><a href="/requested-document"><input type="button" value="PRIVATE FORM BUTTON SENTINEL"></a><textarea>PRIVATE TEXTAREA SENTINEL</textarea></form><input type="button" value="UNLINKED BUTTON SENTINEL"><button>ORDINARY BUTTON SENTINEL</button><a href="javascript:void(0)"><input type="button" value="SCRIPT LINK SENTINEL"></a><a href="http://["><input type="button" value="MALFORMED LINK SENTINEL"></a><a href="/requested-document"><input type="button" aria-hidden="TRUE" value="ARIA CONTROL SENTINEL"></a><div style="display:none"><a href="/requested-document"><input type="button" value="CSS HIDDEN LABEL SENTINEL"></a></div><div style="opacity:0"><a href="/requested-document"><input type="button" value="OPACITY LABEL SENTINEL"></a></div><a href="/requested-document"><input type="button" style="visibility:hidden" value="VISIBILITY LABEL SENTINEL"></a></main>"#.to_string(),""),
                                "/delayed-visible-scope"=>(200,"text/html",r#"<!doctype html><nav>DELAYED VISIBILITY OUTSIDE SENTINEL</nav><article id="late-article" style="opacity:0"><h1>Late visible document</h1><p>Complete late visible requested body.</p></article><script>setTimeout(()=>{document.querySelector('#late-article').style.opacity='1';},700);</script>"#.to_string(),""),
                                "/delayed-scope"=>(200,"text/html",r#"<!doctype html><nav>DELAYED OUTSIDE NAV SENTINEL</nav><main id="late-host"></main><script>setTimeout(()=>{document.querySelector('#late-host').innerHTML='<article id="late-article"><h1>Asynchronously selected document</h1><p>Complete late requested body.</p></article>';},700);</script><aside>DELAYED OUTSIDE AD SENTINEL</aside>"#.to_string(),""),
                                "/scope"=>(200,"text/html",r#"<!doctype html><nav>OUTSIDE NAV SENTINEL</nav><aside>OUTSIDE AD SENTINEL<iframe src="/outside-scope-frame"></iframe></aside><article id="scope-intro" class="chosen"><h1>Scoped article</h1><p>First source body fact.</p><p class="chosen">Nested source detail.</p><iframe src="/frame"></iframe></article><section id="scope-second" class="chosen"><h2>Second source section</h2><p>Second source body fact.</p></section><div style="display:none"><p class="chosen">HIDDEN SCOPE SENTINEL</p></div><div aria-hidden="true"><p id="lost-aria-context">ARIA scope context</p></div><form><p id="lost-form-context">Form scope context</p></form><div aria-hidden="TRUE"><p id="lost-uppercase-aria-context">Uppercase ARIA scope context</p></div><div id="scope-many"><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i><i>x</i></div>"#.to_string(),""),
                                "/outside-scope-frame"=>(200,"text/html","<p>OUTSIDE FRAME SENTINEL</p>".to_string(),""),
                                "/policy"=>(200,"text/html","<main><p>Policy ready</p><div aria-hidden='true'><p>Public ARIA prose</p></div><form><p>Public form prose</p><input value='PRIVATE CONTROL VALUE'></form><div style='display:none'>CSS POLICY SENTINEL</div></main>".to_string(),""),
                                "/scroll-document"=>(200,"text/html",r#"<!doctype html><style>#scroll-body{opacity:0;transition:opacity .15s}</style><main><h1>Visible document introduction</h1><div style="height:2100px"></div><article id="scroll-body"><h2>API-first integration</h2><p>Every requested capability is exposed through secure versioned endpoints.</p></article><div style="height:900px"></div></main><script>new IntersectionObserver((entries,observer)=>{for(const entry of entries)if(entry.isIntersecting){entry.target.style.opacity='1';observer.unobserve(entry.target);}}).observe(document.getElementById('scroll-body'));</script>"#.to_string(),""),
                                "/scroll-disclosures" | "/disclosures"=>(200,"text/html",r#"<!doctype html><main><h1>Public disclosure document</h1><div class="disclosures" role="tablist">
<div id="header-0" role="tab" tabindex="0" aria-controls="panel-0" aria-expanded="false">First question</div>
<div id="panel-0" role="tabpanel" aria-labelledby="header-0" aria-hidden="true" style="display:none"><p>First complete public answer.</p><pre><code>answer one
  indented detail
</code></pre></div>
<div id="header-1" role="tab" tabindex="0" aria-controls="panel-1" aria-expanded="false">Second question</div>
<div id="panel-1" role="tabpanel" aria-labelledby="header-1" aria-hidden="true" style="display:none"><p>Second complete public answer.</p></div></div></main>
<script>for(const h of document.querySelectorAll('.disclosures [role=tab]'))h.addEventListener('click',()=>{
 for(const x of document.querySelectorAll('.disclosures [role=tab]')){const open=x===h;x.setAttribute('aria-expanded',String(open));const p=document.getElementById(x.getAttribute('aria-controls'));p.setAttribute('aria-hidden',String(!open));p.style.display=open?'block':'none';}
 fetch('/disclosure-click?header='+h.id);
});</script>"#.to_string(),""),
                                "/invalid-disclosures"=>(200,"text/html",r#"<!doctype html><main><h1>Public disclosure document</h1><div role="tablist"><div class="disclosures" id="valid-header" role="tab" aria-controls="valid-panel" aria-expanded="false">A valid question</div><div id="valid-panel" role="tabpanel" aria-labelledby="valid-header" aria-hidden="true" style="display:none">Public answer</div><a class="disclosures" id="unsafe-header" role="tab" href="/action-sentinel" aria-controls="unsafe-panel" aria-expanded="false">Navigation question</a><div id="unsafe-panel" role="tabpanel" aria-labelledby="unsafe-header" aria-hidden="true" style="display:none">Wrong action</div></div></main><script>document.querySelector('#valid-header').onclick=()=>fetch('/disclosure-click');</script>"#.to_string(),""),
                                "/navigating-disclosure"=>(200,"text/html",r#"<main><div role="tablist"><div class="disclosures" id="header" role="tab" aria-controls="panel" aria-expanded="false">Public question</div><div id="panel" role="tabpanel" aria-labelledby="header" aria-hidden="true" style="display:none">Public answer</div></div></main><script>document.querySelector('#header').addEventListener('click',()=>{document.querySelector('#header').setAttribute('aria-expanded','true');const p=document.querySelector('#panel');p.setAttribute('aria-hidden','false');p.style.display='block';setTimeout(()=>location.href='/action-sentinel',20);});</script>"#.to_string(),""),
                                "/duplicate-disclosures"=>(200,"text/html",r#"<main><div role="tablist"><div class="disclosures" id="header" role="tab" aria-controls="panel" aria-expanded="false">Public question</div><div id="panel" role="tabpanel" aria-labelledby="header" aria-hidden="true">First</div><div id="panel" role="tabpanel" aria-labelledby="header" aria-hidden="true">Ambiguous</div></div></main>"#.to_string(),""),
                                "/consent-disclosures"=>(200,"text/html",r#"<main><div role="tablist"><button type="button" class="disclosures" id="header" role="tab" aria-controls="panel" aria-expanded="false">Accept consent terms</button><div id="panel" role="tabpanel" aria-labelledby="header" aria-hidden="true">Terms body</div></div></main>"#.to_string(),""),
                                "/form-disclosures"=>(200,"text/html",r#"<main><form><div role="tablist"><button type="submit" class="disclosures" id="header" role="tab" aria-controls="panel" aria-expanded="false">Public question</button><div id="panel" role="tabpanel" aria-labelledby="header" aria-hidden="true">Private form</div></div></form></main>"#.to_string(),""),
                                "/private-redirect"=>(302,"text/html","redirect".to_string(),"Location: http://169.254.169.254/latest/meta-data/\r\n"),
                                "/private-subresource"=>(200,"text/html","<article><p>Public body remains available.</p></article><script type='module' src='http://169.254.169.254/private.mjs'></script>".to_string(),""),
                                "/missing"=>(404,"text/html","<main>Ordinary missing-page response</main>".to_string(),""),
                                "/challenge"=>(200,"text/html","<main>Verify you are human</main>".to_string(),""),
                                "/login"=>(200,"text/html","<main>Sign in to access this app</main>".to_string(),""),
                                "/empty-shell"=>(200,"text/html","<!doctype html><main id='app'></main>".to_string(),""),
                                "/large"=>(200,"text/html",format!("<article>{}</article>","Bounded source text ".repeat(1000)),""),
                                _=>(200,"text/html","<main>Loading</main>".to_string(),""),
                            };
                            let body=if path=="/scroll-disclosures" {
                                body.replace("<main>","<main><div style='height:1100px'></div>").replace("class=\"disclosures\" role=\"tablist\"","class=\"disclosures\" role=\"tablist\" style=\"opacity:0\"") + "<div style='height:900px'></div><script>new IntersectionObserver((entries,observer)=>{for(const e of entries)if(e.isIntersecting){e.target.style.opacity='1';observer.unobserve(e.target);}}).observe(document.querySelector('.disclosures'));</script>"
                            }else{body};
                            let message=format!("HTTP/1.1 {status} Fixture\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",body.len());
                            let _=socket.write_all(message.as_bytes()).await;
                        });
                    }
                    _=tasks.join_next(),if !tasks.is_empty()=>{}
                }
            }
        });
        Self {
            url,
            requests,
            task,
        }
    }
    fn options() -> BrowserOptions {
        BrowserOptions {
            allow_loopback_for_tests: true,
            deadline: Duration::from_secs(15),
            ..Default::default()
        }
    }
}

#[tokio::test]
async fn real_external_modules_frames_css_and_literal_code() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        ready_texts: vec![
            "External module supplies".into(),
            "timeChange".into(),
            "min_time".into(),
        ],
        screenshot: true,
        ..Fixture::options()
    };
    let snapshot = acquire(&format!("{}/article", fixture.url), &options)
        .await
        .expect("real Chromium must render module and frame");
    assert_eq!(snapshot.state, BrowserState::Rendered);
    assert_eq!(snapshot.final_url, snapshot.requested_url);
    assert_eq!(snapshot.http_status, Some(200));
    assert!(snapshot
        .html
        .contains("External module supplies the requested body."));
    assert!(!snapshot.html.contains("CSS HIDDEN SENTINEL"));
    assert!(!snapshot.html.contains("HIDDEN PARENT TEXT"));
    assert!(snapshot.html.contains("Visible descendant text"));
    assert!(snapshot.html.contains("CSS overridden hidden text"));
    assert!(snapshot.html.contains("protected by reCAPTCHA"));
    assert!(!snapshot.html.contains("OPACITY SENTINEL"));
    assert!(!snapshot.html.contains("PRIVATE INPUT SENTINEL"));
    assert!(snapshot.html.contains("Public catalogue description"));
    assert_eq!(
        snapshot.frames.len(),
        1,
        "only the visible real frame is collected"
    );
    assert!(snapshot.frames[0].html.contains("Frame documentation"));
    assert!(snapshot.frames[0]
        .text
        .contains("timeChange min_time max_time"));
    assert!(!snapshot.frames[0].html.contains("HIDDEN FRAME SENTINEL"));
    assert!(snapshot
        .screenshot_png_base64
        .as_deref()
        .unwrap()
        .starts_with("iVBORw0KGgo"));
    let blocks = webfold::to_blocks(&snapshot.html, &snapshot.final_url);
    let (markdown, _, _) = webfold::render(&blocks, None, 1);
    assert!(markdown.contains("# Rendered article"));
    assert!(markdown.contains("line one\n  line two\n```"));
    let requests = fixture.requests.lock().unwrap();
    assert!(requests.iter().any(|p| p == "/dependency.mjs"));
    assert!(requests.iter().any(|p| p == "/frame.mjs"));
}

#[tokio::test]
async fn production_private_authority_is_refused_before_the_browser_is_contacted() {
    // An endpoint nothing listens on: if the browser were contacted first, the error would say so.
    let options = BrowserOptions {
        endpoint: Some("ws://127.0.0.1:1/devtools/browser/none".into()),
        ..Default::default()
    };
    for url in [
        "http://127.0.0.1/",
        "http://[::1]/",
        "http://169.254.169.254/",
        "http://10.1.2.3/",
        "http://localhost/",
        "http://2130706433/",
        "file:///tmp/article.html",
        "http://user:pass@example.com/",
    ] {
        let error = acquire(url, &options).await.unwrap_err();
        assert!(
            !error.contains("browser connect") && !error.contains("browser endpoint"),
            "authority must fail first: {url}: {error}"
        );
    }
}

#[tokio::test]
async fn without_an_endpoint_the_browser_tier_is_unavailable_and_launches_nothing() {
    let options = BrowserOptions {
        endpoint: None,
        ..Default::default()
    };
    // A public literal, so no DNS is involved: the failure must be the missing endpoint.
    let error = acquire("http://93.184.216.34/", &options)
        .await
        .unwrap_err();
    assert!(
        error.contains("browser tier unavailable") && error.contains("WEBFOLD_BROWSER_CDP_URL"),
        "{error}"
    );
}

#[tokio::test]
async fn private_redirect_and_subresource_do_not_escape_proxy() {
    let fixture = Fixture::start().await;
    let result = acquire(
        &format!("{}/private-redirect", fixture.url),
        &Fixture::options(),
    )
    .await;
    assert!(result.is_err(), "private final document must be refused");
    let snapshot = acquire(
        &format!("{}/private-subresource", fixture.url),
        &Fixture::options(),
    )
    .await
    .unwrap();
    assert!(snapshot.html.contains("Public body remains available."));
    assert!(
        snapshot.blockers.iter().any(|e| e.contains("not public")),
        "proxy must report rejected private module"
    );
}
#[tokio::test]
async fn blocked_and_http_error_states_are_explicit() {
    let fixture = Fixture::start().await;
    for (path, state) in [
        ("missing", BrowserState::HttpError),
        ("challenge", BrowserState::Challenge),
        ("login", BrowserState::Authentication),
    ] {
        let snapshot = acquire(&format!("{}/{path}", fixture.url), &Fixture::options())
            .await
            .unwrap_or_else(|error| {
                panic!(
                    "{path}: {error}; received requests {:?}",
                    fixture.requests.lock().unwrap()
                )
            });
        assert_eq!(snapshot.state, state);
    }
}
#[tokio::test]
async fn readiness_and_snapshot_bounds_are_not_success_filler() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        deadline: Duration::from_secs(7),
        ready_texts: vec!["ACTUAL ABSENT BODY".into()],
        ..Fixture::options()
    };
    let snapshot = acquire(&format!("{}/loading", fixture.url), &options)
        .await
        .unwrap();
    assert_eq!(snapshot.state, BrowserState::ReadinessUnmet);
    let options = BrowserOptions {
        max_output_bytes: 1024,
        ..Fixture::options()
    };
    assert!(acquire(&format!("{}/large", fixture.url), &options)
        .await
        .is_err());
}

/// The rendered adapter's target acceptance is the coordinator's readiness
/// selection: with the browser-render capability held, the snapshot carries the
/// route's recorded acceptance or refusal. An absent target keeps the adapter's
/// existing `ReadinessUnmet` state and names `target_absent`; a shell that
/// retains no text names `stable_empty_shell` instead of counting as content. A
/// bypass that checks the literals directly records no route outcome and reddens
/// here.
#[tokio::test]
async fn rendered_target_acceptance_routes_through_the_coordinator_readiness_selection() {
    let fixture = Fixture::start().await;

    let options = BrowserOptions {
        deadline: Duration::from_secs(6),
        ready_texts: vec!["Policy ready".into()],
        ..Fixture::options()
    };
    let snapshot = acquire(&format!("{}/policy", fixture.url), &options)
        .await
        .expect("the registered target renders");
    assert_eq!(snapshot.state, BrowserState::Rendered);
    assert_eq!(
        snapshot.readiness_route.as_deref(),
        Some("readiness_rendered_accepted_target_visible"),
        "the rendered accept must be the coordinator route's recorded acceptance"
    );

    let options = BrowserOptions {
        deadline: Duration::from_secs(5),
        ready_texts: vec!["ACTUAL ABSENT BODY".into()],
        ..Fixture::options()
    };
    let snapshot = acquire(&format!("{}/loading", fixture.url), &options)
        .await
        .expect("a settled shell still returns its diagnostic snapshot");
    assert_eq!(snapshot.state, BrowserState::ReadinessUnmet);
    assert_eq!(
        snapshot.readiness_route.as_deref(),
        Some("readiness_rendered_refused_target_absent"),
        "a settled shell that misses the target must keep the route's refusal name"
    );

    let options = BrowserOptions {
        deadline: Duration::from_secs(5),
        ready_texts: vec!["REQUESTED BODY".into()],
        ..Fixture::options()
    };
    let snapshot = acquire(&format!("{}/empty-shell", fixture.url), &options)
        .await
        .expect("an empty shell still returns its diagnostic snapshot");
    assert_eq!(snapshot.state, BrowserState::ReadinessUnmet);
    assert_eq!(
        snapshot.readiness_route.as_deref(),
        Some("readiness_rendered_refused_stable_empty_shell"),
        "a settled shell with no retained text is refused by name, not accepted"
    );
}

#[tokio::test]
async fn actual_webfold_path_preserves_explicit_extraction_policies() {
    use webfold::html_extract::{AriaHiddenPolicy, ExtractionOptions, FormContentPolicy};
    let fixture = Fixture::start().await;
    let webfold = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let browser = BrowserOptions {
        ready_texts: vec!["Policy ready".into()],
        ..Fixture::options()
    };
    let default = webfold
        .scrape_rendered_with_budget(
            &format!("{}/policy", fixture.url),
            1,
            &browser,
            &ExtractionOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(default.actions_remaining, 0);
    assert!(default.snapshot.html.contains("aria-hidden=\"true\""));
    assert!(default.snapshot.html.contains("<form>"));
    assert!(!default.markdown.contains("Public ARIA prose"));
    assert!(!default.markdown.contains("Public form prose"));
    let options = ExtractionOptions {
        aria_hidden: AriaHiddenPolicy::IncludeSubtree,
        form_content: FormContentPolicy::IncludeNonControlText,
    };
    let explicit = webfold
        .scrape_rendered_with_budget(&format!("{}/policy", fixture.url), 1, &browser, &options)
        .await
        .unwrap();
    assert!(explicit.markdown.contains("Public ARIA prose"));
    assert!(explicit.markdown.contains("Public form prose"));
    assert!(!explicit.markdown.contains("PRIVATE CONTROL VALUE"));
    assert!(!explicit.markdown.contains("CSS POLICY SENTINEL"));
}

#[tokio::test]
async fn exclusive_disclosures_are_captured_before_the_next_closes_them() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        disclosure_selector: Some(".disclosures [role=tab]".into()),
        max_disclosures: 2,
        ready_texts: vec![
            "First complete public answer.".into(),
            "Second complete public answer.".into(),
        ],
        ..Fixture::options()
    };
    let result = acquire(&format!("{}/disclosures", fixture.url), &options).await;
    assert!(
        result.is_ok(),
        "real disclosure activation must succeed: {result:?}"
    );
    let snapshot = result.unwrap();
    assert_eq!(snapshot.state, BrowserState::Rendered);
    assert_eq!(snapshot.disclosures_clicked, 2);
    assert_eq!(snapshot.disclosures.len(), 2);
    assert_eq!(snapshot.disclosures[0].header_id, "header-0");
    assert_eq!(snapshot.disclosures[0].panel_id, "panel-0");
    assert_eq!(snapshot.disclosures[0].heading, "First question");
    assert!(snapshot.disclosures[0].html.contains("First question"));
    assert!(snapshot.disclosures[0]
        .html
        .contains("First complete public answer."));
    assert!(snapshot.disclosures[0]
        .html
        .contains("answer one\n  indented detail\n"));
    assert!(snapshot.disclosures[0]
        .html
        .contains("aria-hidden=\"false\""));
    assert!(snapshot.disclosures[1].html.contains("Second question"));
    assert!(snapshot.disclosures[1]
        .text
        .contains("Second complete public answer."));
    assert!(
        !snapshot.html.contains("First question"),
        "captured pairs are excluded from the residual root clone"
    );
    assert!(!snapshot.html.contains("Second complete public answer."));
    assert!(snapshot
        .disclosures
        .iter()
        .all(|s| s.url == snapshot.final_url));
    assert_eq!(
        fixture
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.starts_with("/disclosure-click?"))
            .count(),
        2
    );
}
#[tokio::test]
async fn closed_disclosure_answers_are_not_default_visible_content() {
    let fixture = Fixture::start().await;
    let snapshot = acquire(&format!("{}/disclosures", fixture.url), &Fixture::options())
        .await
        .unwrap();
    assert!(snapshot.disclosures.is_empty());
    assert_eq!(snapshot.disclosures_clicked, 0);
    assert!(!snapshot.html.contains("First complete public answer."));
    assert!(!snapshot.text.contains("Second complete public answer."));
    assert!(!fixture
        .requests
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.starts_with("/disclosure-click")));
}
#[tokio::test]
async fn unsafe_disclosures_and_over_budget_batches_refuse_before_any_click() {
    let fixture = Fixture::start().await;
    for (path, selector, limit) in [
        ("invalid-disclosures", ".disclosures", 16),
        ("duplicate-disclosures", ".disclosures", 16),
        ("consent-disclosures", ".disclosures", 16),
        ("form-disclosures", ".disclosures", 16),
        ("disclosures", ".disclosures [role=tab]", 1),
        ("disclosures", ".disclosures [role=tab]", 0),
    ] {
        let options = BrowserOptions {
            disclosure_selector: Some(selector.into()),
            max_disclosures: limit,
            ..Fixture::options()
        };
        let result = acquire(&format!("{}/{path}", fixture.url), &options).await;
        assert!(result.is_err(), "must refuse {path} before activation");
    }
    assert!(!fixture
        .requests
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.starts_with("/disclosure-click") || s == "/action-sentinel"));
}

#[tokio::test]
async fn actual_library_disclosures_consume_fuel_and_refuse_insufficient_batches() {
    let fixture = Fixture::start().await;
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        disclosure_selector: Some(".disclosures [role=tab]".into()),
        max_disclosures: 2,
        ready_texts: vec![
            "First complete public answer.".into(),
            "Second complete public answer.".into(),
        ],
        ..Fixture::options()
    };
    let result = engine
        .scrape_rendered_with_budget(
            &format!("{}/disclosures", fixture.url),
            3,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        result.is_ok(),
        "actual budgeted path must capture both exclusive panels: {:?}",
        result.as_ref().err()
    );
    let result = result.unwrap();
    assert_eq!(result.actions_remaining, 0);
    assert_eq!(result.snapshot.disclosures_clicked, 2);
    assert_eq!(result.snapshot.disclosures.len(), 2);
    let first_q = result.markdown.find("First question").unwrap();
    let first_a = result
        .markdown
        .find("First complete public answer.")
        .unwrap();
    let second_q = result.markdown.find("Second question").unwrap();
    let second_a = result
        .markdown
        .find("Second complete public answer.")
        .unwrap();
    assert!(first_q < first_a && first_a < second_q && second_q < second_a);
    assert_eq!(result.markdown.matches("First question").count(), 1);
    assert_eq!(
        result
            .markdown
            .matches("Second complete public answer.")
            .count(),
        1
    );
    assert!(result
        .markdown
        .contains("answer one\n  indented detail\n```"));
    let clicks_before = fixture
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.starts_with("/disclosure-click"))
        .count();
    let rejected = engine
        .scrape_rendered_with_budget(
            &format!("{}/disclosures", fixture.url),
            2,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        rejected.is_err(),
        "navigation plus one action cannot open a two-panel batch"
    );
    assert_eq!(
        fixture
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.starts_with("/disclosure-click"))
            .count(),
        clicks_before
    );
}

#[tokio::test]
async fn disclosure_navigation_and_total_payload_limit_cannot_be_success() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        disclosure_selector: Some(".disclosures".into()),
        ..Fixture::options()
    };
    let navigating = acquire(&format!("{}/navigating-disclosure", fixture.url), &options).await;
    assert!(
        navigating.is_err(),
        "a navigated document cannot retain earlier disclosure body as success"
    );
    let options = BrowserOptions {
        disclosure_selector: Some(".disclosures [role=tab]".into()),
        max_output_bytes: 512,
        ..Fixture::options()
    };
    let bounded = acquire(&format!("{}/disclosures", fixture.url), &options).await;
    assert!(
        bounded.is_err(),
        "aggregate root and observed pairs must fit the byte limit"
    );
}

#[tokio::test]
async fn actual_scrolling_reveals_intersection_body_and_consumes_shared_fuel() {
    let fixture = Fixture::start().await;
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        scroll_document: true,
        ready_texts: vec![
            "API-first integration".into(),
            "Every requested capability is exposed through secure versioned endpoints.".into(),
        ],
        ..Fixture::options()
    };
    let result = engine
        .scrape_rendered_with_budget(
            &format!("{}/scroll-document", fixture.url),
            17,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        result.is_ok(),
        "real bounded scrolling must acquire the body: {:?}",
        result.as_ref().err()
    );
    let result = result.unwrap();
    assert_eq!(result.snapshot.state, BrowserState::Rendered);
    assert!(result.snapshot.scroll_steps > 0 && result.snapshot.scroll_steps <= 16);
    assert_eq!(result.snapshot.disclosures_clicked, 0);
    assert_eq!(
        result.actions_remaining,
        16 - result.snapshot.scroll_steps as u32
    );
    assert!(result.snapshot.html.contains("API-first integration"));
    assert!(result
        .markdown
        .contains("Every requested capability is exposed through secure versioned endpoints."));
}
#[tokio::test]
async fn raw_inner_text_cannot_claim_hidden_body_without_scroll_or_with_insufficient_fuel() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        deadline: Duration::from_secs(6),
        ready_texts: vec![
            "Every requested capability is exposed through secure versioned endpoints.".into(),
        ],
        ..Fixture::options()
    };
    let default = acquire(&format!("{}/scroll-document", fixture.url), &options)
        .await
        .unwrap();
    assert_eq!(default.scroll_steps, 0);
    assert!(
        default.text.contains("Every requested capability"),
        "raw innerText is retained as diagnostic"
    );
    assert!(!default.html.contains("Every requested capability"));
    assert_eq!(default.state, BrowserState::ReadinessUnmet);
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        scroll_document: true,
        ..options
    };
    let partial = engine
        .scrape_rendered_with_budget(
            &format!("{}/scroll-document", fixture.url),
            2,
            &options,
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(partial.snapshot.scroll_steps, 1);
    assert_eq!(partial.snapshot.state, BrowserState::ReadinessUnmet);
    assert!(partial
        .snapshot
        .blockers
        .iter()
        .any(|s| s.contains("before document bottom")));
    assert_eq!(partial.actions_remaining, 0);
    assert!(partial.markdown.is_empty());
    assert!(!partial.snapshot.html.contains("Every requested capability"));
}

#[tokio::test]
async fn scrolling_and_disclosures_share_one_ui_budget_before_any_extra_click() {
    let fixture = Fixture::start().await;
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        scroll_document: true,
        disclosure_selector: Some(".disclosures [role=tab]".into()),
        max_disclosures: 2,
        ready_texts: vec![
            "First complete public answer.".into(),
            "Second complete public answer.".into(),
        ],
        ..Fixture::options()
    };
    let result = engine
        .scrape_rendered_with_budget(
            &format!("{}/scroll-disclosures", fixture.url),
            17,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        result.is_ok(),
        "shared fuel must serve real scroll and exclusive disclosures: {:?}",
        result.as_ref().err()
    );
    let result = result.unwrap();
    assert!(result.snapshot.scroll_steps > 0);
    assert_eq!(result.snapshot.disclosures_clicked, 2);
    assert_eq!(
        result.actions_remaining as usize
            + result.snapshot.scroll_steps
            + result.snapshot.disclosures_clicked,
        16
    );
    assert!(result.markdown.contains("First complete public answer."));
    assert!(result.markdown.contains("Second complete public answer."));
    let clicks = fixture
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.starts_with("/disclosure-click"))
        .count();
    let refused = engine
        .scrape_rendered_with_budget(
            &format!("{}/scroll-disclosures", fixture.url),
            3,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        refused.is_err(),
        "two scroll moves exhaust fuel before the two-tab batch"
    );
    assert_eq!(
        fixture
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.starts_with("/disclosure-click"))
            .count(),
        clicks
    );
}

#[tokio::test]
async fn explicit_document_scope_retains_order_and_only_contained_frames() {
    let fixture = Fixture::start().await;
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        document_selector: Some(".chosen".into()),
        max_frames: 1,
        ready_texts: vec![
            "First source body fact.".into(),
            "Second source body fact.".into(),
            "timeChange".into(),
        ],
        ..Fixture::options()
    };
    let result = engine
        .scrape_rendered_with_budget(
            &format!("{}/scope", fixture.url),
            1,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        result.is_ok(),
        "real explicit document scope must acquire: {:?}",
        result.as_ref().err()
    );
    let result = result.unwrap();
    assert_eq!(result.snapshot.state, BrowserState::Rendered);
    assert_eq!(result.snapshot.document_scope.as_deref(), Some(".chosen"));
    assert!(
        result.snapshot.text.contains("OUTSIDE AD SENTINEL"),
        "whole-page raw text remains diagnostic"
    );
    assert!(!result.snapshot.html.contains("OUTSIDE AD SENTINEL"));
    assert!(!result.snapshot.html.contains("OUTSIDE NAV SENTINEL"));
    assert!(!result.snapshot.html.contains("HIDDEN SCOPE SENTINEL"));
    assert_eq!(
        result
            .snapshot
            .html
            .matches("Nested source detail.")
            .count(),
        1,
        "ancestor dedup must retain each source node once"
    );
    assert_eq!(
        result.snapshot.frames.len(),
        1,
        "outside-scope frames cannot supply readiness or Markdown"
    );
    assert!(!result.markdown.contains("OUTSIDE FRAME SENTINEL"));
    assert!(!result.markdown.contains("OUTSIDE AD SENTINEL"));
    assert!(result.markdown.contains("Frame documentation"));
    assert!(
        result.markdown.find("First source body fact.").unwrap()
            < result.markdown.find("Second source body fact.").unwrap()
    );
}
#[tokio::test]
async fn document_scope_refuses_invalid_empty_excess_and_lost_policy_context() {
    let fixture = Fixture::start().await;
    for selector in [
        "[",
        ".absent",
        "#scope-many > i",
        "#lost-aria-context",
        "#lost-form-context",
        "#lost-uppercase-aria-context",
    ] {
        let options = BrowserOptions {
            document_selector: Some(selector.into()),
            ..Fixture::options()
        };
        let result = acquire(&format!("{}/scope", fixture.url), &options).await;
        assert!(
            result.is_err(),
            "scope {selector:?} must refuse instead of whole-page fallback"
        );
    }
}
#[tokio::test]
async fn scoped_readiness_cannot_use_outside_body_diagnostic() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        deadline: Duration::from_secs(6),
        document_selector: Some("#scope-second".into()),
        ready_texts: vec!["OUTSIDE AD SENTINEL".into()],
        ..Fixture::options()
    };
    let snapshot = acquire(&format!("{}/scope", fixture.url), &options)
        .await
        .unwrap();
    assert!(snapshot.text.contains("OUTSIDE AD SENTINEL"));
    assert!(!snapshot.html.contains("OUTSIDE AD SENTINEL"));
    assert!(snapshot.frames.is_empty());
    assert_eq!(snapshot.state, BrowserState::ReadinessUnmet);
}

#[tokio::test]
async fn scoped_disclosures_cannot_reintroduce_outside_answers() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        document_selector: Some("main".into()),
        disclosure_selector: Some(".disclosures [role=tab]".into()),
        ready_texts: vec![
            "First complete public answer.".into(),
            "Second complete public answer.".into(),
        ],
        ..Fixture::options()
    };
    let result = acquire(&format!("{}/disclosures", fixture.url), &options).await;
    assert!(
        result.is_ok(),
        "contained disclosures must retain actual answer pairs: {:?}",
        result.as_ref().err()
    );
    let snapshot = result.unwrap();
    assert_eq!(snapshot.disclosures_clicked, 2);
    assert_eq!(snapshot.state, BrowserState::Rendered);
    let clicks = fixture
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.starts_with("/disclosure-click"))
        .count();
    let outside = BrowserOptions {
        document_selector: Some("h1".into()),
        ..options
    };
    let refused = acquire(&format!("{}/disclosures", fixture.url), &outside).await;
    assert!(
        refused.is_err(),
        "outside-scoped answer activation must refuse before click"
    );
    assert_eq!(
        fixture
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.starts_with("/disclosure-click"))
            .count(),
        clicks
    );
}

#[tokio::test]
async fn public_link_labels_are_opt_in_and_never_private_form_values() {
    let fixture = Fixture::start().await;
    let default = acquire(&format!("{}/link-labels", fixture.url), &Fixture::options())
        .await
        .unwrap();
    assert!(!default.included_link_labels);
    assert!(!default.html.contains("Download &amp; read"));
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        include_link_labels: true,
        document_selector: Some("#labels".into()),
        ready_texts: vec!["Download & read <full> document".into()],
        deadline: Duration::from_secs(6),
        ..Fixture::options()
    };
    let result = engine
        .scrape_rendered_with_budget(
            &format!("{}/link-labels", fixture.url),
            1,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        result.is_ok(),
        "observed public link label must acquire: {:?}",
        result.as_ref().err()
    );
    let result = result.unwrap();
    assert_eq!(
        result.snapshot.state,
        BrowserState::Rendered,
        "observed label must contribute CSS-retained readiness text"
    );
    assert!(result.snapshot.included_link_labels);
    assert!(result
        .snapshot
        .html
        .contains("Download &amp; read &lt;full&gt; document"));
    assert!(result
        .snapshot
        .html
        .contains("href=\"/requested-document\""));
    assert!(result.markdown.contains("Download & read <full> document"));
    assert!(result
        .markdown
        .contains(&format!("{}/requested-document", fixture.url)));
    for label in [
        "PRIVATE TEXT INPUT SENTINEL",
        "PRIVATE PASSWORD SENTINEL",
        "PRIVATE HIDDEN SENTINEL",
        "PRIVATE FORM BUTTON SENTINEL",
        "PRIVATE TEXTAREA SENTINEL",
        "UNLINKED BUTTON SENTINEL",
        "ORDINARY BUTTON SENTINEL",
        "SCRIPT LINK SENTINEL",
        "MALFORMED LINK SENTINEL",
        "ARIA CONTROL SENTINEL",
        "CSS HIDDEN LABEL SENTINEL",
        "OPACITY LABEL SENTINEL",
        "VISIBILITY LABEL SENTINEL",
    ] {
        assert!(
            !result.snapshot.html.contains(label),
            "ineligible label {label} must remain omitted"
        );
        assert!(!result.markdown.contains(label));
    }
    assert!(
        !fixture
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|s| s == "/requested-document"),
        "label observation must never click or navigate its link"
    );
}
#[tokio::test]
async fn default_link_label_cannot_satisfy_requested_readiness() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        document_selector: Some("#labels".into()),
        ready_texts: vec!["Download & read <full> document".into()],
        deadline: Duration::from_secs(6),
        ..Fixture::options()
    };
    let snapshot = acquire(&format!("{}/link-labels", fixture.url), &options)
        .await
        .unwrap();
    assert_eq!(snapshot.state, BrowserState::ReadinessUnmet);
    assert!(!snapshot.html.contains("Download &amp; read"));
}

#[tokio::test]
async fn observed_button_link_children_preserve_css_and_aria_context() {
    let fixture = Fixture::start().await;
    let default = acquire(&format!("{}/link-labels", fixture.url), &Fixture::options())
        .await
        .unwrap();
    assert!(!default.html.contains("FY 2026 Income Limits"));
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        include_link_labels: true,
        document_selector: Some("#labels".into()),
        ready_texts: vec!["FY 2026 Income Limits".into()],
        deadline: Duration::from_secs(6),
        ..Fixture::options()
    };
    let result = engine
        .scrape_rendered_with_budget(
            &format!("{}/link-labels", fixture.url),
            1,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        result.is_ok(),
        "observed button link children must acquire: {:?}",
        result.as_ref().err()
    );
    let result = result.unwrap();
    assert_eq!(
        result.snapshot.state,
        BrowserState::Rendered,
        "observed button child label must reach readiness"
    );
    assert!(result
        .snapshot
        .html
        .contains("<strong>FY 2026 Income Limits</strong>"));
    assert!(
        result.snapshot.html.contains("aria-hidden=\"TRUE\""),
        "nested child ARIA context must remain observed HTML"
    );
    assert!(result.snapshot.html.contains("ARIA BUTTON CHILD SENTINEL"));
    assert!(result.markdown.contains("FY 2026 Income Limits"));
    assert!(result
        .markdown
        .contains(&format!("{}/datasets/il/il2026", fixture.url)));
    for sentinel in [
        "HIDDEN BUTTON CHILD SENTINEL",
        "SUBMIT BUTTON SENTINEL",
        "PRIVATE FORM CHILD BUTTON SENTINEL",
        "ARIA BUTTON CONTROL SENTINEL",
    ] {
        assert!(
            !result.snapshot.html.contains(sentinel),
            "ineligible button child {sentinel} must remain omitted"
        );
        assert!(!result.markdown.contains(sentinel));
    }
    assert!(
        !result.markdown.contains("ARIA BUTTON CHILD SENTINEL"),
        "normal extraction ARIA policy must still filter preserved child"
    );
    assert!(
        !fixture
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|s| s == "/datasets/il/il2026"),
        "observing a button label must not navigate"
    );
}
#[tokio::test]
async fn invalid_scope_selector_exposes_bounded_observation_reason() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        document_selector: Some("[".into()),
        ..Fixture::options()
    };
    let result = acquire(&format!("{}/scope", fixture.url), &options).await;
    assert!(result.is_err(), "invalid selector must refuse");
    let error = result.unwrap_err();
    assert!(
        error.contains("not a valid selector"),
        "diagnostic must expose the actual static DOM reason: {error}"
    );
    assert!(
        error.len() <= 1100,
        "observation reason must be bounded without a stack dump"
    );
}

#[tokio::test]
async fn delayed_selected_region_waits_for_actual_body_after_document_complete() {
    let fixture = Fixture::start().await;
    let engine = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let options = BrowserOptions {
        document_selector: Some("#late-article".into()),
        ready_selector: Some("#late-article".into()),
        ready_texts: vec!["Complete late requested body.".into()],
        deadline: Duration::from_secs(6),
        ..Fixture::options()
    };
    let result = engine
        .scrape_rendered_with_budget(
            &format!("{}/delayed-scope", fixture.url),
            1,
            &options,
            &Default::default(),
        )
        .await;
    assert!(
        result.is_ok(),
        "complete document must wait for its real asynchronously inserted selected region: {:?}",
        result.as_ref().err()
    );
    let result = result.unwrap();
    assert_eq!(result.snapshot.state, BrowserState::Rendered);
    assert!(result
        .snapshot
        .html
        .contains("Complete late requested body."));
    assert!(result
        .markdown
        .contains("# Asynchronously selected document"));
    assert!(result.markdown.contains("Complete late requested body."));
    for sentinel in [
        "DELAYED OUTSIDE NAV SENTINEL",
        "DELAYED OUTSIDE AD SENTINEL",
    ] {
        assert!(result.snapshot.text.contains(sentinel));
        assert!(!result.snapshot.html.contains(sentinel));
        assert!(!result.markdown.contains(sentinel));
    }
}
#[tokio::test]
async fn absent_selected_region_refuses_at_bounded_observation_end() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        document_selector: Some(".permanently-absent".into()),
        deadline: Duration::from_secs(3),
        ..Fixture::options()
    };
    let result = acquire(&format!("{}/delayed-scope", fixture.url), &options).await;
    assert!(
        result.is_err(),
        "absent selection must never fall back to the whole document"
    );
    let error = result.unwrap_err();
    assert!(
        error.contains("document scope remained absent or invisible"),
        "missing scope must wait then refuse with its terminal reason: {error}"
    );
}

#[tokio::test]
async fn matched_region_waits_for_actual_css_visibility() {
    let fixture = Fixture::start().await;
    let options = BrowserOptions {
        document_selector: Some("#late-article".into()),
        ready_texts: vec!["Complete late visible requested body.".into()],
        deadline: Duration::from_secs(6),
        ..Fixture::options()
    };
    let result = acquire(&format!("{}/delayed-visible-scope", fixture.url), &options).await;
    assert!(
        result.is_ok(),
        "a matching region may become visible through its real page handler: {:?}",
        result.as_ref().err()
    );
    let snapshot = result.unwrap();
    assert_eq!(snapshot.state, BrowserState::Rendered);
    assert!(snapshot
        .html
        .contains("Complete late visible requested body."));
    assert!(!snapshot
        .html
        .contains("DELAYED VISIBILITY OUTSIDE SENTINEL"));
}
