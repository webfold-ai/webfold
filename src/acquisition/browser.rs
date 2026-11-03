//! Isolated Chromium visual DOM acquisition, with a validating upstream proxy.
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::{protocol::WebSocketConfig, Message};

use crate::acquisition::coordinator::{
    select_rendered_readiness, BrowserRenderCapability, ReadinessRouteOutcome,
};
use crate::acquisition::readiness::{Observation, ReadinessPolicy};

const MAX_NETWORK: usize = 64 * 1024 * 1024;
const MAX_PROTOCOL: usize = 24 * 1024 * 1024;
static PROFILE_ID: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug)]
pub struct BrowserOptions {
    pub executable: PathBuf,
    pub deadline: Duration,
    pub max_output_bytes: usize,
    pub max_frames: usize,
    pub ready_text: Option<String>,
    /// Every literal must appear in retained root/frame/disclosure text for readiness.
    pub ready_texts: Vec<String>,
    pub ready_selector: Option<String>,
    /// Explicit source-ordered root regions; absent retains the whole document.
    pub document_selector: Option<String>,
    /// Retain visible button labels in ordinary public links, outside all forms.
    pub include_link_labels: bool,
    pub exclude_selectors: Vec<String>,
    pub screenshot: bool,
    /// Explicit ordinary tab disclosures; never enabled by default.
    pub disclosure_selector: Option<String>,
    pub max_disclosures: usize,
    /// Opt-in bounded viewport traversal; the final viewport is retained.
    pub scroll_document: bool,
    /// Shared bound for actual scroll moves and disclosure activations.
    pub max_ui_actions: usize,
    /// Explicit integration fixture authority; private non-loopback IPs stay refused.
    pub allow_loopback_for_tests: bool,
}
/// The Chromium to drive when none is named: `WEBFOLD_BROWSER`, then `CHROME_BIN`, then the
/// usual install locations (Google Chrome, then a Playwright-managed Chromium), falling back
/// to the historical `/opt/google/chrome/chrome` so a missing browser reports that path.
pub fn default_executable() -> PathBuf {
    for var in ["WEBFOLD_BROWSER", "CHROME_BIN"] {
        if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            return PathBuf::from(v);
        }
    }
    let fixed = PathBuf::from("/opt/google/chrome/chrome");
    if fixed.exists() {
        return fixed;
    }
    for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"] {
        if let Some(found) = std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|d| d.join(name)).find(|c| c.is_file())) {
            return found;
        }
    }
    let roots = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").map(PathBuf::from).into_iter().chain([PathBuf::from("/opt/pw-browsers")]);
    for root in roots {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("chromium-")))
            .collect();
        dirs.sort();
        if let Some(chrome) = dirs.iter().rev().map(|d| d.join("chrome-linux").join("chrome")).find(|c| c.is_file()) {
            return chrome;
        }
    }
    fixed
}

/// Chrome refuses to start as root without `--no-sandbox` (containers, CI).
fn running_as_root() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        return std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0);
    }
    #[allow(unreachable_code)]
    false
}

impl Default for BrowserOptions {
    fn default() -> Self {
        Self {
            executable: default_executable(),
            deadline: Duration::from_secs(20),
            max_output_bytes: 8 * 1024 * 1024,
            max_frames: 8,
            ready_text: None,
            ready_texts: Vec::new(),
            ready_selector: None,
            document_selector: None,
            include_link_labels: false,
            exclude_selectors: Vec::new(),
            screenshot: false,
            disclosure_selector: None,
            max_disclosures: 16,
            scroll_document: false,
            max_ui_actions: 32,
            allow_loopback_for_tests: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum BrowserState {
    Rendered,
    Empty,
    Challenge,
    Authentication,
    HttpError,
    ReadinessUnmet,
}
#[derive(Clone, Debug, Serialize)]
pub struct FrameSnapshot {
    pub url: String,
    pub html: String,
    pub text: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct DisclosureSnapshot {
    pub header_id: String,
    pub panel_id: String,
    pub heading: String,
    /// Filtered observed header and open panel fragments, in that order.
    pub html: String,
    pub text: String,
    pub url: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct BrowserSnapshot {
    pub requested_url: String,
    pub final_url: String,
    pub title: String,
    pub html: String,
    /// Raw root innerText diagnostic; readiness uses CSS-retained text instead.
    pub text: String,
    pub frames: Vec<FrameSnapshot>,
    pub disclosures: Vec<DisclosureSnapshot>,
    pub disclosures_clicked: usize,
    pub scroll_steps: usize,
    pub document_scope: Option<String>,
    pub included_link_labels: bool,
    pub http_status: Option<u16>,
    pub state: BrowserState,
    /// The coordinator readiness route's recorded outcome when the rendered
    /// browser-render capability registered target literals:
    /// `readiness_rendered_accepted_target_visible` or a
    /// `readiness_rendered_refused_<name>`. `None` when no target was
    /// registered, where the adapter's existing acceptance is the decision.
    pub readiness_route: Option<String>,
    pub blockers: Vec<String>,
    /// PNG screenshot as base64, absent unless explicitly requested.
    pub screenshot_png_base64: Option<String>,
}
struct Process {
    child: Child,
    profile: PathBuf,
}
impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{}", self.child.id())])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}
struct Proxy {
    task: tokio::task::JoinHandle<()>,
    address: SocketAddr,
    blockers: Arc<Mutex<Vec<String>>>,
}
impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}
struct Address {
    host: String,
    port: u16,
    path: String,
}
fn authority(raw: &str, default: u16) -> Result<(String, u16), String> {
    if raw.is_empty() || raw.contains(['@', '\\', '%', '\r', '\n', ' ', '\t']) {
        return Err("invalid URL authority".into());
    }
    let (host, port) = if let Some(ip) = raw.strip_prefix('[') {
        let (host, rest) = ip.split_once(']').ok_or("invalid IPv6 authority")?;
        host.parse::<Ipv6Addr>().map_err(|_| "invalid IPv6 host")?;
        let port = if rest.is_empty() {
            default
        } else {
            rest.strip_prefix(':')
                .ok_or("invalid IPv6 port")?
                .parse()
                .map_err(|_| "invalid port")?
        };
        (host.to_string(), port)
    } else if let Some((host, port)) = raw.rsplit_once(':') {
        if host.contains(':') {
            return Err("IPv6 requires brackets".into());
        }
        (host.to_string(), port.parse().map_err(|_| "invalid port")?)
    } else {
        (raw.to_string(), default)
    };
    if port == 0 || host.is_empty() || !host.is_ascii() {
        return Err("unsupported authority".into());
    }
    if host.parse::<IpAddr>().is_err()
        && (!host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            || host.starts_with('.')
            || host.ends_with('.')
            || host.contains(".."))
    {
        return Err("invalid hostname".into());
    }
    Ok((host, port))
}
fn address(url: &str) -> Result<Address, String> {
    if url.len() > 8192 || url.chars().any(|c| c.is_control()) {
        return Err("URL bound/control character".into());
    }
    let (rest, default) = if let Some(r) = url.strip_prefix("https://") {
        (r, 443)
    } else if let Some(r) = url.strip_prefix("http://") {
        (r, 80)
    } else {
        return Err("browser requires HTTP(S)".into());
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, port) = authority(&rest[..end], default)?;
    let tail = rest[end..].split('#').next().unwrap_or("");
    Ok(Address {
        host,
        port,
        path: if tail.starts_with('/') {
            tail.to_string()
        } else {
            format!("/{tail}")
        },
    })
}
fn permitted(ip: IpAddr, local: bool) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            if ip.is_loopback() {
                return local;
            }
            !(a == 0
                || a == 10
                || a == 127
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && (b == 168 || (b == 0 && (c == 0 || c == 2))))
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(ip) => {
            if let Some(ip) = ip.to_ipv4_mapped() {
                return permitted(IpAddr::V4(ip), local);
            }
            if ip.is_loopback() {
                return local;
            }
            let s = ip.segments();
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 2 || s[1] == 0xdb8))
                && s[0] != 0x2002
        }
    }
}
async fn resolve(host: &str, port: u16, local: bool) -> Result<Vec<SocketAddr>, String> {
    let values = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .map_err(|_| "DNS deadline")?
    .map_err(|e| format!("browser DNS: {e}"))?
    .take(33)
    .collect::<Vec<_>>();
    if values.is_empty() || values.len() > 32 || values.iter().any(|a| !permitted(a.ip(), local)) {
        return Err("browser address is not public or exceeds DNS bound".into());
    }
    Ok(values)
}
async fn relay<R: tokio::io::AsyncRead + Unpin, W: tokio::io::AsyncWrite + Unpin>(
    mut r: R,
    mut w: W,
    total: Arc<AtomicUsize>,
) -> Result<(), String> {
    let mut buf = [0u8; 8192];
    loop {
        let n = r.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            let _ = w.shutdown().await;
            return Ok(());
        }
        if total.fetch_add(n, Ordering::Relaxed).saturating_add(n) > MAX_NETWORK {
            return Err("network byte budget exceeded".into());
        }
        w.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
    }
}
async fn proxy_connection(
    mut client: TcpStream,
    local: bool,
    total: Arc<AtomicUsize>,
    progress: Arc<Mutex<String>>,
) -> Result<(), String> {
    *progress.lock().unwrap() = "proxy accepted connection".into();
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= 16384 {
            return Err("proxy header limit".into());
        }
        header.push(client.read_u8().await.map_err(|e| e.to_string())?);
    }
    let text = std::str::from_utf8(&header).map_err(|_| "proxy header encoding")?;
    let mut words = text
        .lines()
        .next()
        .ok_or("empty proxy request")?
        .split_whitespace();
    let method = words.next().ok_or("missing method")?;
    let target = words.next().ok_or("missing target")?;
    let version = words.next().ok_or("missing version")?;
    if words.next().is_some() || !version.starts_with("HTTP/1.") {
        return Err("invalid proxy request line".into());
    }
    let (host, port, path) = if method == "CONNECT" {
        let (h, p) = authority(target, 443)?;
        (h, p, None)
    } else {
        let a = address(target)?;
        if !target.starts_with("http://") {
            return Err("HTTPS requires CONNECT".into());
        }
        (a.host, a.port, Some(a.path))
    };
    *progress.lock().unwrap() = format!("proxy {method} authority {host}:{port}");
    let mut upstream = None;
    for ip in resolve(&host, port, local).await? {
        if let Ok(Ok(s)) =
            tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(ip)).await
        {
            upstream = Some(s);
            break;
        }
    }
    let mut upstream = upstream.ok_or("public upstream connection failed")?;
    *progress.lock().unwrap() = format!(
        "proxy upstream connected {method} {host}:{port}, header bytes {} terminator {}",
        header.len(),
        header.ends_with(b"\r\n\r\n")
    );
    if let Some(path) = path {
        let end = text.find("\r\n").ok_or("missing header line")?;
        upstream
            .write_all(format!("{method} {path} {version}\r\n{}", &text[end + 2..]).as_bytes())
            .await
            .map_err(|e| e.to_string())?;
    } else {
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .map_err(|e| e.to_string())?;
    }
    let (cr, cw) = client.into_split();
    let (ur, uw) = upstream.into_split();
    tokio::try_join!(relay(cr, uw, total.clone()), relay(ur, cw, total))?;
    Ok(())
}
impl Proxy {
    async fn start(
        local: bool,
        lifetime: Duration,
        progress: Arc<Mutex<String>>,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        let blockers = Arc::new(Mutex::new(Vec::new()));
        let report = blockers.clone();
        let total = Arc::new(AtomicUsize::new(0));
        let task = tokio::spawn(async move {
            let mut tasks = tokio::task::JoinSet::new();
            let mut count = 0;
            loop {
                tokio::select! {
                    socket=listener.accept()=>{
                        let Ok((s,_))=socket else{break};count+=1;if count>128{report.lock().unwrap().push("connection budget exceeded".into());break;}
                        let total=total.clone();let report=report.clone();let progress=progress.clone();tasks.spawn(async move{
                            let result=tokio::time::timeout(lifetime,proxy_connection(s,local,total,progress.clone())).await;
                            let error=match result{Ok(Err(e))=>Some(e),Err(_)=>Some("proxy connection deadline".into()),_=>None};
                            if let Some(e)=error{*progress.lock().unwrap()=format!("proxy failure: {e}");let mut r=report.lock().unwrap();if r.len()<64{r.push(e);}}
                        });
                    }
                    _=tasks.join_next(),if !tasks.is_empty()=>{}
                }
            }
        });
        Ok(Self {
            task,
            address,
            blockers,
        })
    }
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;
struct Cdp {
    socket: Socket,
    next: u64,
    session: Option<String>,
    status: Option<u16>,
    main_frame: Option<String>,
    progress: Arc<Mutex<String>>,
    notes: Vec<String>,
}
impl Cdp {
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        *self.progress.lock().unwrap() = format!("CDP {method}");
        self.next += 1;
        let id = self.next;
        let mut message = json!({"id":id,"method":method,"params":params});
        if let Some(s) = &self.session {
            message["sessionId"] = json!(s);
        }
        self.socket
            .send(Message::Text(message.to_string()))
            .await
            .map_err(|e| e.to_string())?;
        for _ in 0..100000 {
            let item = self
                .socket
                .next()
                .await
                .ok_or("CDP closed")?
                .map_err(|e| e.to_string())?;
            let Message::Text(text) = item else { continue };
            if text.len() > MAX_PROTOCOL {
                return Err("CDP message bound".into());
            }
            let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            if v["method"] == "Network.responseReceived"
                && v["params"]["type"] == "Document"
                && self
                    .main_frame
                    .as_ref()
                    .is_some_and(|id| v["params"]["frameId"].as_str() == Some(id.as_str()))
            {
                self.status = v["params"]["response"]["status"]
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok());
            }
            if v["id"].as_u64() == Some(id) {
                if !v["error"].is_null() {
                    return Err(format!("CDP {method}: {}", v["error"]));
                }
                return Ok(v["result"].clone());
            }
        }
        Err("CDP event budget".into())
    }
    async fn evaluate(
        &mut self,
        expression: String,
        context: Option<u64>,
    ) -> Result<Value, String> {
        let mut p = json!({"expression":expression,"returnByValue":true,"awaitPromise":true});
        if let Some(c) = context {
            p["contextId"] = json!(c);
        }
        let v = self.call("Runtime.evaluate", p).await?;
        if !v["exceptionDetails"].is_null() {
            return Err(observation_error(&v["exceptionDetails"]));
        }
        v["result"]["value"]
            .as_object()
            .map(|_| v["result"]["value"].clone())
            .ok_or("invalid DOM observation result".into())
    }
}
fn observation_error(detail: &Value) -> String {
    let description = detail["exception"]["description"]
        .as_str()
        .or_else(|| detail["text"].as_str())
        .unwrap_or("unknown reason");
    let reason: String = description
        .lines()
        .next()
        .unwrap_or("unknown reason")
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect();
    format!("DOM observation exception: {reason}")
}
const OBSERVE: &str = r#"(()=>{
 const limit=OPTIONS.limit, exclude=OPTIONS.exclude;let nodes=0,size=0;const visibleParts=[];
 DISCLOSURE_GUARDS
 SCOPE_GUARDS
 let captured=null;if(OPTIONS.capture){const pair=bind(OPTIONS.capture);if(!opened(pair))return {captured:false};captured=pair;}
 const esc=s=>s.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
 const walk=n=>{
  if(++nodes>100000)throw Error('DOM node bound');
  if(n.nodeType===3){const st=n.parentElement&&getComputedStyle(n.parentElement);if(st&&(st.visibility==='hidden'||st.visibility==='collapse'))return '';size+=n.data.length;if(size>limit)throw Error('DOM text bound');visibleParts.push(n.data);return esc(n.data);}
  if(n.nodeType!==1)return '';const tag=n.localName.toLowerCase();
  if(['script','style','template','noscript','textarea','select'].includes(tag))return '';
  if(exclude.some(s=>n.matches(s)))return '';const st=getComputedStyle(n);
  if(st.display==='none'||Number(st.opacity)===0)return '';
  if(tag==='input'||tag==='button'){
   const anchor=n.closest('a[href]');
   if(!OPTIONS.link_labels||n.type!=='button'||n.closest('form')||!anchor
     ||!['http:','https:'].includes(anchor.protocol)
     ||(n.getAttribute('aria-hidden')||'').toLowerCase()==='true'
     ||st.visibility==='hidden'||st.visibility==='collapse')return '';
   if(tag==='button'){let body='';for(const child of n.childNodes)body+=walk(child);if(body.length>limit)throw Error('DOM button label bound');return body;}
   const label=n.value;size+=label.length;if(size>limit)throw Error('DOM link label bound');
   visibleParts.push(label);return esc(label);
  }
  if(tag==='iframe'||tag==='frame')return '';
  let attrs='';for(const k of ['href','src','alt','title','colspan','rowspan','class','id','role','aria-controls','aria-labelledby','aria-expanded','aria-hidden']){
   const v=n.getAttribute(k);if(v!==null){size+=v.length;attrs+=' '+k+'="'+esc(v)+'"';}}
  if(size>limit)throw Error('DOM attribute bound');let body='';for(const c of n.childNodes)body+=walk(c);
  const outTag=tag;const result='<'+outTag+attrs+'>'+body+'</'+outTag+'>';
  if(result.length>limit)throw Error('DOM output bound');return result;
 };
 let html='',visibleText='',scopePending=false;if(captured){const h=walk(captured.header),cut=visibleParts.length;html=h+walk(captured.panel);visibleText=visibleParts.slice(cut).join('');}else{const roots=scopedRoots();scopePending=!!OPTIONS.scope&&roots.length===0;for(const root of roots)html+=walk(root);if(html.length>limit)throw Error('scoped DOM output bound');visibleText=visibleParts.join('');}
 return {scope_pending:scopePending,captured:!!captured,heading:captured?captured.header.innerText:'',url:location.href,title:document.title,html,visible_text:visibleText,text:captured?captured.panel.innerText:document.body?.innerText||'',
 status:performance.getEntriesByType('navigation')[0]?.responseStatus||null,ready:document.readyState,selector:!OPTIONS.selector||!!document.querySelector(OPTIONS.selector)};
})()"#;
const SCOPE_GUARDS: &str = r#"
 const scopedRoots=()=>{
  if(!OPTIONS.scope)return document.body?[document.body]:[];
  if(document.readyState!=='complete')return [];
  const matches=Array.from(document.querySelectorAll(OPTIONS.scope));
  if(matches.length>100000)throw Error('document scope match bound');
  if(!matches.length)return [];
  const set=new Set(matches),roots=[];let work=0;
  for(const n of matches){let covered=false,hidden=false,policy=false;
   for(let p=n;p;p=p.parentElement){
    if(++work>100000)throw Error('document scope ancestry bound');
    const st=getComputedStyle(p);if(st.display==='none'||Number(st.opacity)===0
      ||['script','style','template','noscript','input','textarea','select','button'].includes(p.localName)
      ||OPTIONS.exclude.some(s=>p.matches(s)))hidden=true;
    if(p!==n){if(set.has(p))covered=true;if(p.localName==='form'||(p.getAttribute('aria-hidden')||'').toLowerCase()==='true')policy=true;}
   }
   if(covered||hidden)continue;if(policy)throw Error('document scope loses ancestor policy');
   roots.push(n);if(roots.length>16)throw Error('document scope region bound');
  }
  return roots;
 };
"#;
const DISCLOSURE_GUARDS: &str = r#"
 const visible=n=>{const v=getComputedStyle(n).visibility;if(v==='hidden'||v==='collapse')return false;
  for(let p=n;p;p=p.parentElement){const s=getComputedStyle(p);if(s.display==='none'||Number(s.opacity)===0)return false;}return true;};
 const unique=id=>{if(!id||id.length>256||/[\x00-\x1f\x7f]/.test(id))throw Error('disclosure identifier bound');
  const all=document.querySelectorAll('#'+CSS.escape(id));if(all.length!==1)throw Error('ambiguous disclosure identifier');return all[0];};
 const bind=item=>{
  if(location.href!==item.url)throw Error('disclosure URL changed');
  const header=unique(item.header_id),panel=unique(item.panel_id);
  if(header===panel||header.getAttribute('role')!=='tab'||panel.getAttribute('role')!=='tabpanel'
    ||header.getAttribute('aria-controls')!==panel.id||panel.getAttribute('aria-labelledby')!==header.id
    ||!header.closest('[role="tablist"]'))throw Error('disclosure reciprocal binding');
  if(!['div','span','button'].includes(header.localName)||(header.localName==='button'&&header.getAttribute('type')!=='button')
    ||header.closest('form,a,label,[role="dialog"],[role="alertdialog"]')||panel.closest('form')
    ||header.querySelector('form,a,input,textarea,select,button')||panel.querySelector('form')
    ||['href','formaction','formtarget','formmethod'].some(k=>header.hasAttribute(k))
    ||header.hasAttribute('disabled')||header.getAttribute('aria-disabled')==='true')throw Error('unsafe disclosure control');
  const heading=header.innerText.trim();if(!heading||heading.length>65536||heading!==item.heading||!visible(header))throw Error('disclosure heading changed or hidden');
  if(/(?:consent|cookies?|privacy|terms|agree|accept|decline|log[ -]?in|sign[ -]?(?:in|up)|register|registration|password|captcha|verify|checkout|payment|subscribe|登录|注册|验证码)/i.test(heading))throw Error('restricted disclosure control');
  if(OPTIONS.scope){const roots=scopedRoots();if(![header,panel].every(n=>roots.some(r=>r===n||r.contains(n))))throw Error('disclosure outside document scope');}
  return {header,panel};
 };
 const opened=pair=>pair.header.getAttribute('aria-expanded')==='true'&&pair.panel.getAttribute('aria-hidden')==='false'
    &&visible(pair.panel)&&!!pair.panel.innerText.trim();
"#;
fn observation(o: &BrowserOptions) -> String {
    observation_for(o, None)
}
fn observation_for(o: &BrowserOptions, capture: Option<&Value>) -> String {
    OBSERVE.replace("DISCLOSURE_GUARDS", DISCLOSURE_GUARDS).replace("SCOPE_GUARDS", SCOPE_GUARDS).replace("OPTIONS", &json!({"limit":o.max_output_bytes,"exclude":o.exclude_selectors,"selector":o.ready_selector,"scope":o.document_selector,"link_labels":o.include_link_labels,"capture":capture}).to_string())
}
async fn disclosure_candidates(
    cdp: &mut Cdp,
    selector: &str,
    limit: usize,
    o: &BrowserOptions,
) -> Result<Value, String> {
    let code = r#"(()=>{
      DISCLOSURE_GUARDS
      SCOPE_GUARDS
      const all=document.querySelectorAll(OPTIONS.selector);if(all.length>1024)throw Error('disclosure match bound');
      if(!all.length)return {pending:true};const items=[];const ids=new Set();
      for(const header of all){
       const expanded=header.getAttribute('aria-expanded');if(expanded!=='false'&&expanded!=='true')throw Error('invalid disclosure state');
       const item={header_id:header.id,panel_id:header.getAttribute('aria-controls'),heading:header.innerText.trim(),url:location.href};
       const pair=bind(item);if(ids.has(item.panel_id)||ids.has(item.header_id))throw Error('duplicate disclosure target');ids.add(item.header_id);ids.add(item.panel_id);
       if(expanded==='false'){if(pair.panel.getAttribute('aria-hidden')!=='true')throw Error('invalid closed disclosure');items.push(item);}
      }
      if(items.length>OPTIONS.limit)throw Error('disclosure action budget exceeded');
      return {pending:false,items};
    })()"#.replace("DISCLOSURE_GUARDS", DISCLOSURE_GUARDS).replace("SCOPE_GUARDS",SCOPE_GUARDS).replace("OPTIONS", &json!({"selector":selector,"limit":limit,"scope":o.document_selector,"exclude":o.exclude_selectors}).to_string());
    cdp.evaluate(code, None).await
}
async fn capture_disclosures(
    cdp: &mut Cdp,
    o: &BrowserOptions,
    candidates: &[Value],
    end: Instant,
) -> Result<(Vec<DisclosureSnapshot>, Vec<String>), String> {
    let mut captures = Vec::new();
    let mut exclusions = Vec::new();
    let mut bytes = 0usize;
    for item in candidates {
        let code = r#"(()=>{
          DISCLOSURE_GUARDS
          SCOPE_GUARDS
          const item=ITEM;const {header,panel}=bind(item);
          if(header.getAttribute('aria-expanded')!=='false'||panel.getAttribute('aria-hidden')!=='true')throw Error('disclosure state changed');
          header.click();
          if(location.href!==item.url)throw Error('disclosure navigated');
          return {clicked:true,exclude:['#'+CSS.escape(header.id),'#'+CSS.escape(panel.id)]};
        })()"#.replace("DISCLOSURE_GUARDS", DISCLOSURE_GUARDS).replace("SCOPE_GUARDS",SCOPE_GUARDS).replace("OPTIONS",&json!({"scope":o.document_selector,"exclude":o.exclude_selectors}).to_string()).replace("ITEM", &item.to_string());
        if cdp.evaluate(code, None).await?["clicked"] != true {
            return Err("disclosure activation was not observed".into());
        }
        let capture = loop {
            let observed = cdp.evaluate(observation_for(o, Some(item)), None).await?;
            if observed["captured"] == true {
                break observed;
            }
            if Instant::now() >= end {
                return Err("disclosure did not open within acquisition deadline".into());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        if string(&capture, "url")? != string(item, "url")? {
            return Err("disclosure document URL changed".into());
        }
        let snapshot = DisclosureSnapshot {
            header_id: string(item, "header_id")?,
            panel_id: string(item, "panel_id")?,
            heading: string(&capture, "heading")?,
            html: string(&capture, "html")?,
            text: string(&capture, "visible_text")?,
            url: string(&capture, "url")?,
        };
        bytes = bytes
            .checked_add(snapshot.html.len() + snapshot.text.len() + snapshot.heading.len())
            .ok_or("disclosure size overflow")?;
        if bytes > o.max_output_bytes {
            return Err("disclosure byte budget exceeded".into());
        }
        let selectors = cdp.evaluate(format!("(()=>{{const item={};return {{selectors:['#'+CSS.escape(item.header_id),'#'+CSS.escape(item.panel_id)]}};}})()", item), None).await?;
        for selector in selectors["selectors"]
            .as_array()
            .ok_or("missing disclosure exclusions")?
        {
            exclusions.push(
                selector
                    .as_str()
                    .ok_or("invalid disclosure exclusion")?
                    .to_string(),
            );
        }
        captures.push(snapshot);
    }
    Ok((captures, exclusions))
}
fn string(v: &Value, key: &str) -> Result<String, String> {
    v[key]
        .as_str()
        .map(str::to_string)
        .ok_or(format!("snapshot missing {key}"))
}
fn frame_ids(
    v: &Value,
    out: &mut Vec<(String, String, String)>,
    limit: usize,
) -> Result<(), String> {
    if let Some(children) = v["childFrames"].as_array() {
        for c in children {
            if out.len() >= limit {
                return Err("frame budget exceeded".into());
            }
            out.push((
                string(&c["frame"], "id")?,
                string(&c["frame"], "url")?,
                string(&v["frame"], "id")?,
            ));
            frame_ids(c, out, limit)?;
        }
    }
    Ok(())
}
async fn collect(cdp: &mut Cdp, o: &BrowserOptions) -> Result<(Value, Vec<FrameSnapshot>), String> {
    let root = cdp.evaluate(observation(o), None).await?;
    let tree = cdp.call("Page.getFrameTree", json!({})).await?;
    let mut ids = Vec::new();
    if o.document_selector.is_some() {
        frame_ids(&tree["frameTree"], &mut ids, 128)?;
    } else {
        frame_ids(&tree["frameTree"], &mut ids, o.max_frames)?;
    }
    let mut frame_options = o.clone();
    frame_options.document_selector = None;
    let mut frames = Vec::new();
    let mut size = string(&root, "html")?.len() + string(&root, "text")?.len();
    let mut excluded = HashSet::new();
    for (id, url, parent) in ids {
        if excluded.contains(&parent) {
            excluded.insert(id);
            continue;
        }
        if !url.starts_with("https://") && !url.starts_with("http://") {
            excluded.insert(id);
            continue;
        }
        let frame_address = address(&url)?;
        let root_url = string(&root, "url")?;
        let root_address = address(&root_url)?;
        if frame_address.host.to_ascii_lowercase() != root_address.host.to_ascii_lowercase()
            || frame_address.port != root_address.port
            || url.starts_with("https://") != root_url.starts_with("https://")
        {
            if cdp.notes.len() < 32 && !cdp.notes.iter().any(|s| s == "cross-origin frame excluded")
            {
                cdp.notes.push("cross-origin frame excluded".into());
            }
            excluded.insert(id);
            continue;
        }
        let owner = cdp.call("DOM.getFrameOwner", json!({"frameId":id})).await?;
        let node = cdp
            .call(
                "DOM.resolveNode",
                json!({"backendNodeId":owner["backendNodeId"]}),
            )
            .await?;
        if parent == string(&tree["frameTree"]["frame"], "id")? && o.document_selector.is_some() {
            let scoped = cdp.call("Runtime.callFunctionOn", json!({"objectId":node["object"]["objectId"],"returnByValue":true,
                "functionDeclaration":format!("function(){{{}return scopedRoots().some(n=>n===this||n.contains(this));}}",SCOPE_GUARDS.replace("OPTIONS",&json!({"scope":o.document_selector,"exclude":o.exclude_selectors}).to_string()))})).await?;
            if scoped["exceptionDetails"].is_object() {
                return Err(observation_error(&scoped["exceptionDetails"]));
            }
            if scoped["result"]["value"] != true {
                excluded.insert(id);
                continue;
            }
        }
        let visible = cdp.call("Runtime.callFunctionOn",json!({"objectId":node["object"]["objectId"],"returnByValue":true,
            "functionDeclaration":"function(){for(let n=this;n;n=n.parentElement){const s=getComputedStyle(n);if(s.display==='none'||Number(s.opacity)===0)return false;if(n===this&&(s.visibility==='hidden'||s.visibility==='collapse'))return false;}return true;}"})).await?;
        if visible["result"]["value"] != true {
            excluded.insert(id);
            continue;
        }
        let world = cdp
            .call(
                "Page.createIsolatedWorld",
                json!({"frameId":id,"worldName":"webfold-observation"}),
            )
            .await?;
        let context = world["executionContextId"]
            .as_u64()
            .ok_or("missing frame context")?;
        let v = cdp
            .evaluate(observation(&frame_options), Some(context))
            .await?;
        let html = string(&v, "html")?;
        let text = string(&v, "visible_text")?;
        size = size
            .checked_add(html.len() + text.len())
            .ok_or("snapshot size overflow")?;
        if size > o.max_output_bytes {
            return Err("snapshot byte budget exceeded".into());
        }
        if frames.len() >= o.max_frames {
            return Err("retained frame budget exceeded".into());
        }
        frames.push(FrameSnapshot {
            url: string(&v, "url")?,
            html,
            text,
        });
    }
    if size > o.max_output_bytes {
        return Err("snapshot byte budget exceeded".into());
    }
    Ok((root, frames))
}
fn blocked_document(root: &Value) -> Result<bool, String> {
    let text = string(root, "text")?.to_lowercase();
    Ok(root["status"].as_u64().is_some_and(|s| s >= 400)
        || [
            "verify you are human",
            "checking your browser",
            "access denied",
            "sign in to access",
            "requires you to be signed in",
            "login required",
        ]
        .iter()
        .any(|s| text.contains(s)))
}
async fn scroll_document(
    cdp: &mut Cdp,
    o: &BrowserOptions,
    url: &str,
    end: Instant,
) -> Result<usize, String> {
    let mut steps = 0usize;
    let mut distance = 0f64;
    for _ in 0..o.max_ui_actions.min(16) {
        if Instant::now() >= end {
            return Err("scroll acquisition deadline".into());
        }
        let code = r#"(()=>{
          if(location.href!==OPTIONS.url)throw Error('scroll document URL changed');
          const before=window.scrollY,height=document.scrollingElement?.scrollHeight||0;
          if(before+window.innerHeight>=height-1)return {done:true};
          const delta=Math.min(4096,Math.max(1,window.innerHeight),OPTIONS.remaining);
          window.scrollBy({top:delta,left:0,behavior:'instant'});
          return {done:false,before};
        })()"#
            .replace(
                "OPTIONS",
                &json!({"url":url,"remaining":65536.0-distance}).to_string(),
            );
        let request = cdp.evaluate(code, None).await?;
        if request["done"] == true {
            break;
        }
        let before = request["before"]
            .as_f64()
            .ok_or("missing scroll position")?;
        let mut previous = before;
        let mut stable = 0;
        let mut after = before;
        for sample in 0..6 {
            if Instant::now() >= end {
                return Err("scroll settlement deadline".into());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            let value = cdp.evaluate(format!("(()=>{{if(location.href!=={})throw Error('scroll document URL changed');return {{y:window.scrollY}};}})()", json!(url)), None).await?;
            after = value["y"]
                .as_f64()
                .ok_or("missing settled scroll position")?;
            if after == previous {
                stable += 1;
            } else {
                stable = 0;
                previous = after;
            }
            if sample >= 3 && stable >= 2 {
                break;
            }
        }
        let moved = (after - before).abs();
        if moved < 0.5 {
            break;
        }
        distance += moved;
        if !distance.is_finite() || distance > 65536.0 {
            return Err("scroll distance bound exceeded".into());
        }
        steps += 1;
        if distance >= 65536.0 {
            break;
        }
    }
    let bottom = cdp.evaluate(format!("(()=>{{if(location.href!=={})throw Error('scroll document URL changed');return {{bottom:window.scrollY+window.innerHeight>=(document.scrollingElement?.scrollHeight||0)-1}};}})()",json!(url)),None).await?;
    if bottom["bottom"] != true && cdp.notes.len() < 32 {
        cdp.notes
            .push("scroll traversal stopped before document bottom at its bounded limit".into());
    }
    Ok(steps)
}
/// No saved session or external browser profile is used.
pub async fn acquire(url: &str, o: &BrowserOptions) -> Result<BrowserSnapshot, String> {
    if o.deadline.is_zero()
        || o.deadline > Duration::from_secs(60)
        || o.max_output_bytes == 0
        || o.max_output_bytes > 8 * 1024 * 1024
        || o.max_frames > 16
        || o.max_disclosures > 16
        || o.max_ui_actions > 32
        || o.disclosure_selector
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 1024)
        || o.exclude_selectors.len() > 32
        || o.exclude_selectors.iter().any(|s| s.len() > 1024)
        || o.ready_texts.len() > 32
        || o.ready_texts.iter().any(|s| s.len() > 65536)
        || o.ready_text.as_ref().is_some_and(|s| s.len() > 65536)
        || o.ready_selector.as_ref().is_some_and(|s| s.len() > 1024)
        || o.document_selector
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 1024)
    {
        return Err("invalid browser bounds".into());
    }
    let progress = Arc::new(Mutex::new("URL validation".to_string()));
    tokio::time::timeout(o.deadline, acquire_inner(url, o, progress.clone()))
        .await
        .map_err(|_| {
            format!(
                "browser acquisition deadline exceeded during {}",
                progress.lock().unwrap()
            )
        })?
}
async fn acquire_inner(
    url: &str,
    o: &BrowserOptions,
    progress: Arc<Mutex<String>>,
) -> Result<BrowserSnapshot, String> {
    let a = address(url)?;
    resolve(&a.host, a.port, o.allow_loopback_for_tests).await?;
    let proxy = Proxy::start(o.allow_loopback_for_tests, o.deadline, progress.clone()).await?;
    let profile = std::env::temp_dir().join(format!(
        "webfold-acquisition-{}-{}",
        std::process::id(),
        PROFILE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&profile).map_err(|e| e.to_string())?;
    let mut command = Command::new(&o.executable);
    command
        .args([
            "--headless=new",
            "--disable-gpu",
            "--password-store=basic",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--disable-quic",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--proxy-bypass-list=<-loopback>",
            "--window-size=1280,720",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .args(running_as_root().then_some("--no-sandbox"))
        .arg(format!("--proxy-server=http://{}", proxy.address))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&profile);
            return Err(format!("Chromium launch: {e}"));
        }
    };
    let mut process = Process { child, profile };
    *progress.lock().unwrap() = "Chromium startup".into();
    let endpoint = loop {
        if let Some(status) = process.child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("Chromium exited before CDP: {status}"));
        }
        if let Ok(text) = std::fs::read_to_string(process.profile.join("DevToolsActivePort")) {
            let mut lines = text.lines();
            let port = lines.next().and_then(|p| p.parse::<u16>().ok());
            let route = lines.next();
            if let (Some(port), Some(route)) = (port, route) {
                if route.starts_with("/devtools/browser/") {
                    break format!("ws://127.0.0.1:{port}{route}");
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let config = WebSocketConfig {
        max_message_size: Some(MAX_PROTOCOL),
        max_frame_size: Some(MAX_PROTOCOL),
        ..Default::default()
    };
    let (socket, _) = tokio_tungstenite::connect_async_with_config(
        endpoint.as_str(),
        Some(config.clone()),
        false,
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut cdp = Cdp {
        socket,
        next: 0,
        session: None,
        status: None,
        main_frame: None,
        progress,
        notes: Vec::new(),
    };
    let target = cdp.call("Target.createTarget", json!({"url":url})).await?;
    let page_endpoint = format!(
        "{}/devtools/page/{}",
        endpoint
            .split("/devtools/browser/")
            .next()
            .ok_or("invalid browser endpoint")?,
        string(&target, "targetId")?
    );
    cdp.socket.close(None).await.map_err(|e| e.to_string())?;
    let (socket, _) =
        tokio_tungstenite::connect_async_with_config(page_endpoint, Some(config), false)
            .await
            .map_err(|e| e.to_string())?;
    cdp.socket = socket;
    cdp.session = None;
    cdp.call("Page.enable", json!({})).await?;
    cdp.call("Runtime.enable", json!({})).await?;
    cdp.call("Runtime.runIfWaitingForDebugger", json!({}))
        .await?;
    let tree = cdp.call("Page.getFrameTree", json!({})).await?;
    cdp.main_frame = Some(string(&tree["frameTree"]["frame"], "id")?);
    cdp.call("Network.enable", json!({})).await?;
    let start = Instant::now();
    let mut previous = String::new();
    let mut stable = 0;
    let mut disclosures = Vec::new();
    let mut scroll_steps = 0;
    let mut scroll_done = !o.scroll_document;
    let mut scrolled_url = None;
    let mut disclosures_done = o.disclosure_selector.is_none();
    let mut collection_options = o.clone();
    let budget = o.deadline.saturating_sub(Duration::from_secs(2));
    // The rendered readiness policy: the registered literals over the adapter's
    // settled-observation window. `stable >= 3` is four equal observations (the
    // first sets `previous`, then three equal comparisons), so the window is
    // four and the policy's read bound is kept above it: an unsettled page
    // records `shell_unstable`, not a consumed observation budget.
    const READINESS_WINDOW: usize = 4;
    let readiness_policy = ReadinessPolicy::new(
        o.ready_text
            .iter()
            .cloned()
            .chain(o.ready_texts.iter().cloned()),
        READINESS_WINDOW,
        2 * READINESS_WINDOW,
    );
    let readiness_capability =
        BrowserRenderCapability::of_target(&readiness_policy.required_target);
    let mut readiness_observations: Vec<Observation> = Vec::with_capacity(READINESS_WINDOW);
    let mut readiness_outcome: Option<ReadinessRouteOutcome> = None;
    let (root, frames, ready) = loop {
        let (root, frames) = match collect(&mut cdp, &collection_options).await {
            Err(e)
                if start.elapsed() < budget
                    && [
                        "Execution context was destroyed",
                        "Cannot find context",
                        "No frame with given id",
                    ]
                    .iter()
                    .any(|s| e.contains(s)) =>
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
            result => result?,
        };
        if disclosures
            .first()
            .is_some_and(|p: &DisclosureSnapshot| root["url"].as_str() != Some(p.url.as_str()))
        {
            return Err("disclosure document URL changed after activation".into());
        }
        let document_loaded = root["ready"] == "complete"
            && root["url"]
                .as_str()
                .is_some_and(|u| u.starts_with("http://") || u.starts_with("https://"));
        if scrolled_url
            .as_ref()
            .is_some_and(|u: &String| root["url"].as_str() != Some(u.as_str()))
        {
            return Err("scroll document URL changed after activation".into());
        }
        if !scroll_done && document_loaded {
            if !blocked_document(&root)? {
                let url = string(&root, "url")?;
                scroll_steps = scroll_document(&mut cdp, o, &url, start + budget).await?;
                if scroll_steps > 0 {
                    scrolled_url = Some(url);
                }
            }
            scroll_done = true;
            continue;
        }
        if !disclosures_done && document_loaded && scroll_done && root["scope_pending"] != true {
            if blocked_document(&root)? {
                disclosures_done = true;
            } else {
                let candidates = disclosure_candidates(
                    &mut cdp,
                    o.disclosure_selector.as_ref().unwrap(),
                    o.max_disclosures
                        .min(o.max_ui_actions.saturating_sub(scroll_steps)),
                    o,
                )
                .await?;
                if candidates["pending"] == false {
                    let items = candidates["items"]
                        .as_array()
                        .ok_or("missing disclosure candidates")?;
                    let (captured, exclusions) =
                        capture_disclosures(&mut cdp, o, items, start + budget).await?;
                    disclosures = captured;
                    collection_options.exclude_selectors.extend(exclusions);
                    disclosures_done = true;
                    continue;
                }
            }
        }
        let mut text = string(&root, "visible_text")?;
        for f in &frames {
            text.push_str(&f.text);
        }
        for panel in &disclosures {
            text.push_str(&panel.text);
        }
        readiness_observations.push(Observation::new(text.clone()));
        if readiness_observations.len() > READINESS_WINDOW {
            readiness_observations.remove(0);
        }
        let target_ready = match select_rendered_readiness(
            readiness_capability,
            &readiness_observations,
            &readiness_policy,
        ) {
            Some(outcome) => {
                let accepted = outcome.accepted_text().is_some();
                readiness_outcome = Some(outcome);
                accepted
            }
            // No registered target: the adapter's existing acceptance stands.
            None => true,
        };
        let ready = root["scope_pending"] != true
            && scroll_done
            && disclosures_done
            && root["url"]
                .as_str()
                .is_some_and(|u| u.starts_with("http://") || u.starts_with("https://"))
            && root["ready"] == "complete"
            && root["selector"] == true
            && target_ready;
        if text == previous {
            stable += 1;
        } else {
            stable = 0;
            previous = text;
        }
        if ready && stable >= 3 {
            break (root, frames, true);
        }
        if start.elapsed() >= budget {
            if root["scope_pending"] == true {
                return Err(
                    "document scope remained absent or invisible within acquisition deadline"
                        .into(),
                );
            }
            break (root, frames, false);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let final_url = string(&root, "url")?;
    let a = address(&final_url)?;
    resolve(&a.host, a.port, o.allow_loopback_for_tests).await?;
    let text = string(&root, "text")?;
    let combined = format!(
        "{}{}",
        text,
        frames.iter().map(|f| f.text.as_str()).collect::<String>()
    );
    let combined = format!(
        "{}{}",
        combined,
        disclosures
            .iter()
            .map(|p| p.text.as_str())
            .collect::<String>()
    );
    let output_bytes = string(&root, "html")?.len()
        + text.len()
        + frames
            .iter()
            .map(|f| f.html.len() + f.text.len())
            .sum::<usize>()
        + disclosures
            .iter()
            .map(|p| p.html.len() + p.text.len() + p.heading.len())
            .sum::<usize>();
    if output_bytes > o.max_output_bytes {
        return Err("snapshot and disclosure byte budget exceeded".into());
    }
    let lower = combined.to_lowercase();
    let http_status = root["status"]
        .as_u64()
        .filter(|s| *s > 0)
        .and_then(|s| u16::try_from(s).ok())
        .or(cdp.status);
    let state = if http_status.is_some_and(|s| s >= 400) {
        BrowserState::HttpError
    } else if [
        "verify you are human",
        "checking your browser",
        "access denied",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        BrowserState::Challenge
    } else if [
        "sign in to access",
        "requires you to be signed in",
        "login required",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        BrowserState::Authentication
    } else if !ready {
        BrowserState::ReadinessUnmet
    } else if combined.trim().is_empty() {
        BrowserState::Empty
    } else {
        BrowserState::Rendered
    };
    let screenshot_png_base64 = if o.screenshot {
        let v = cdp
            .call(
                "Page.captureScreenshot",
                json!({"format":"png","captureBeyondViewport":false}),
            )
            .await?;
        let data = string(&v, "data")?;
        if data.len() > 8 * 1024 * 1024 {
            return Err("screenshot byte budget".into());
        }
        Some(data)
    } else {
        None
    };
    let mut blockers = proxy.blockers.lock().unwrap().clone();
    blockers.extend(cdp.notes);
    Ok(BrowserSnapshot {
        requested_url: url.to_string(),
        final_url,
        title: string(&root, "title")?,
        html: string(&root, "html")?,
        text,
        frames,
        scroll_steps,
        document_scope: o.document_selector.clone(),
        included_link_labels: o.include_link_labels,
        disclosures_clicked: disclosures.len(),
        disclosures,
        http_status,
        state,
        readiness_route: readiness_outcome.as_ref().map(|outcome| outcome.name()),
        blockers,
        screenshot_png_base64,
    })
}
