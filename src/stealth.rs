//! webfold stealth — Obscura's fingerprint spoof as HashTrinity NB Set flags.
//!
//! Sang adapt on Obscura browser.rs/page.rs showed:
//!   ×5  builder methods (`stealth()`, `proxy()`, `storage_dir`, `user_agent`, `block`)
//!   ×3  evaluate-into-page patterns (canvas, webgl, webrtc scripts)
//!   ×2  query_selector → DOM evaluate patterns
//!
//! HashTrinity face mapping:
//!   NB (Set)     = each spoof flag — presence, idempotent, set once
//!   B  (Map)     = profile rotation (Chrome version → config, replace on write)
//!   B/U (Accum)  = injected script body fragments accumulated per domain
//!   4th (Graph)  = interceptor chains (request → handler adjacency)

// ─────────────────────────────────────────────────────────────────────────────
// §1. STEALTH FLAGS (NB Set — presence, idempotent)
// ─────────────────────────────────────────────────────────────────────────────

/// Each flag is NB Set: once present, stays. Collapse of Obscura's ×5 builder
/// methods into a bitfield.
impl hashtrinity::Coord for StealthFlag {
    fn coord(&self) -> u64 {
        *self as u64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StealthFlag {
    Canvas,        // Canvas2D noise injection
    WebGl,         // WebGL getParameter/readPixels spoof
    WebRtc,        // WebRTC IP leak prevention
    Audio,         // AudioContext fingerprint match Chrome
    Navigator,     // navigator.webdriver, plugins, platform
    WebGpu,        // GPU adapter info spoof
    Screen,        // screen resolution/fixed
    Battery,       // battery API stubs
    Fonts,         // font enumeration spoof
    Timezone,      // timezone pinning for Date/Intl
    Geolocation,   // geolocation stubs
    Performance,   // performance API spoof
    ChromeRuntime, // chrome.runtime API stubs
}

#[derive(Debug, Clone)]
pub struct StealthConfig {
    // NB Set: which spoofs are active
    pub enabled_flags: hashtrinity::Table<StealthFlag, bool>,
    // B Map: Chrome version profile (Obscura's profile rotation)
    pub chrome_major: u64,
    pub chrome_minor: u64,
    pub chrome_build: u64,
    pub chrome_patch: u64,
    // NB: platform
    pub platform: String,
    // B/U: custom script fragments injected into each page
    pub custom_scripts: Vec<String>,
}

impl Default for StealthConfig {
    fn default() -> Self {
        Self {
            enabled_flags: hashtrinity::Table::new(),
            chrome_major: 145,
            chrome_minor: 0,
            chrome_build: 0,
            chrome_patch: 0,
            platform: "Win32".to_string(),
            custom_scripts: Vec::new(),
        }
    }
}

impl StealthConfig {
    pub fn new() -> Self {
        Self::default()
    }

    // NB Set: set the flag, idempotent
    pub fn enable(&mut self, flag: StealthFlag) -> Self {
        self.enabled_flags.mark(flag);
        self.clone()
    }

    pub fn enable_all(&mut self) {
        let all = [
            StealthFlag::Canvas,
            StealthFlag::WebGl,
            StealthFlag::WebRtc,
            StealthFlag::Audio,
            StealthFlag::Navigator,
            StealthFlag::Screen,
            StealthFlag::Battery,
            StealthFlag::Fonts,
            StealthFlag::Timezone,
            StealthFlag::Geolocation,
            StealthFlag::Performance,
            StealthFlag::ChromeRuntime,
        ];
        for f in all {
            self.enabled_flags.mark(f);
        }
    }

    pub fn has(&self, flag: StealthFlag) -> bool {
        self.enabled_flags.has(&flag)
    }

    pub fn is_enabled(&self) -> bool {
        !self.enabled_flags.is_empty()
    }

    // ── Chrome version string (B Map rotation) ──
    pub fn chrome_version(&self) -> String {
        format!(
            "{}.{}.{}.{}",
            self.chrome_major, self.chrome_minor, self.chrome_build, self.chrome_patch
        )
    }

    pub fn user_agent(&self) -> String {
        match self.platform.as_str() {
            "Win32" | "Windows" => {
                format!(
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.{}.{}.{} Safari/537.36",
                    self.chrome_major, self.chrome_minor, self.chrome_build, self.chrome_patch
                )
            }
            "MacIntel" | "Mac" => {
                format!(
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.{}.{}.{} Safari/537.36",
                    self.chrome_major, self.chrome_minor, self.chrome_build, self.chrome_patch
                )
            }
            "Linux" | "Linux x86_64" => {
                format!(
                    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.{}.{}.{} Safari/537.36",
                    self.chrome_major, self.chrome_minor, self.chrome_build, self.chrome_patch
                )
            }
            _ => {
                format!(
                    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.{}.{}.{} Safari/537.36",
                    self.chrome_major, self.chrome_minor, self.chrome_build, self.chrome_patch
                )
            }
        }
    }

    // ── The spoof scripts (NB Set → JS string generation) ──

    /// Generate all enabled stealth injection scripts — collapse of Obscura's ×3
    /// `page.evaluate()` patterns into one script block.
    /// Returns the JS to inject via `--eval` or into the HTML head.
    pub fn injection_script(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        parts.push("(function(){".to_string());

        if self.has(StealthFlag::Navigator) {
            parts.push(self.navigator_spoof());
        }
        if self.has(StealthFlag::Canvas) {
            parts.push(self.canvas_spoof());
        }
        if self.has(StealthFlag::WebGl) {
            parts.push(self.webgl_spoof());
        }
        if self.has(StealthFlag::WebRtc) {
            parts.push(self.webrtc_spoof());
        }
        if self.has(StealthFlag::Audio) {
            parts.push(self.audio_spoof());
        }
        if self.has(StealthFlag::Screen) {
            parts.push(self.screen_spoof());
        }
        if self.has(StealthFlag::Battery) {
            parts.push(self.battery_spoof());
        }
        if self.has(StealthFlag::Fonts) {
            parts.push(self.fonts_spoof());
        }
        if self.has(StealthFlag::Timezone) {
            parts.push(self.timezone_spoof());
        }
        if self.has(StealthFlag::Geolocation) {
            parts.push(self.geolocation_spoof());
        }
        if self.has(StealthFlag::Performance) {
            parts.push(self.performance_spoof());
        }
        if self.has(StealthFlag::ChromeRuntime) {
            parts.push(self.chrome_runtime_spoof());
        }

        // Custom scripts accumulated via B/U merge
        for script in &self.custom_scripts {
            parts.push(script.clone());
        }

        parts.push("})();".to_string());
        parts.join("\n")
    }

    fn navigator_spoof(&self) -> String {
        format!(
            r##"Object.defineProperty(navigator,'webdriver',{{get:()=>undefined}});
Object.defineProperty(navigator,'plugins',{{get:()=>[{{name:'Chrome PDF Plugin',filename:'internal-pdf-viewer'}},{{name:'Chrome PDF Viewer',filename:'mhjfbmdgcfjbbpaeojofohoefgiehjai'}},{{name:'Native Client',filename:'internal-nacl-plugin'}}]}});
Object.defineProperty(navigator,'languages',{{get:()=>['en-US','en']}});
Object.defineProperty(navigator,'platform',{{get:()=>'{}'}});
navigator.k__oldQuery=window.navigator[''''].constructor.prototype.querySelector;
"##,
            self.platform
        )
    }

    fn canvas_spoof(&self) -> String {
        r##"const _orig_getImageData=CanvasRenderingContext2D.prototype.getImageData;
CanvasRenderingContext2D.prototype.getImageData=function(x,y,w,h){
let img=_orig_getImageData.call(this,x,y,w,h);
const d=img.data;
const noise=1+0.5*(Math.random()-0.5);
for(let i=0;i<d.length;i+=4){d[i]+=noise;d[i+1]+=noise;d[i+2]+=noise;}
return img;};
CanvasRenderingContext2D.prototype.measureText=(function(orig){return function(txt){
const m=orig.call(this,txt);
m.width+=0.1*Math.random();
return m;};})(CanvasRenderingContext2D.prototype.measureText);
"##
        .to_string()
    }

    fn webgl_spoof(&self) -> String {
        r##"const orig_getParameter=WebGLRenderingContext.prototype.getParameter;
WebGLRenderingContext.prototype.getParameter=function(p){
const UNMASKED_VENDOR=0x9245,UNMASKED_RENDERER=0x9246,RENDERER=0x1F01,VENDOR=0x1F00;
if(p===UNMASKED_VENDOR||p===VENDOR)return'Intel Inc.';
if(p===UNMASKED_RENDERER||p===RENDERER)return'Intel Iris OpenGL Engine';
return orig_getParameter.call(this,p);};
const orig_readPixels=WebGLRenderingContext.prototype.readPixels;
WebGLRenderingContext.prototype.readPixels=function(x,y,w,h,f,t,b){
orig_readPixels.call(this,x,y,w,h,f,t,b);
const d=new Uint8Array(b);
const noise=0.5*(Math.random()-0.5);
for(let i=0;i<d.length;i++)d[i]+=noise;
b.set(d);};
"##
        .to_string()
    }

    fn webrtc_spoof(&self) -> String {
        r##"RTCPeerConnection.prototype.createDataChannel=function(){
return null;};
const orig_createOffer=RTCPeerConnection.prototype.createOffer;
RTCPeerConnection.prototype.createOffer=function(){
return orig_createOffer.call(this).then(o=>{o.sdp=o.sdp.replace(/IP4\s+\d+\.\d+\.\d+\.\d+/g,'IP4 0.0.0.0');return o;});};
"##.to_string()
    }

    fn audio_spoof(&self) -> String {
        r##"const orig_getChannelData=AudioBuffer.prototype.getChannelData;
AudioBuffer.prototype.getChannelData=function(c){
const d=orig_getChannelData.call(this,c);
const noise=0.001*(Math.random()-0.5);
for(let i=0;i<d.length;i++)d[i]+=noise;
return d;};
"##
        .to_string()
    }

    fn screen_spoof(&self) -> String {
        r##"Object.defineProperty(screen,'width',{get:()=>1920});
Object.defineProperty(screen,'height',{get:()=>1080});
Object.defineProperty(screen,'availWidth',{get:()=>1920});
Object.defineProperty(screen,'availHeight',{get:()=>1040});
Object.defineProperty(screen,'colorDepth',{get:()=>24});
Object.defineProperty(screen,'pixelDepth',{get:()=>24});
"##
        .to_string()
    }

    fn battery_spoof(&self) -> String {
        r##"if(navigator.getBattery){const orig=navigator.getBattery.bind(navigator);
navigator.getBattery=function(){return orig().then(b=>{
Object.defineProperty(b,'charging',{get:()=>true});
Object.defineProperty(b,'chargingTime',{get:()=>0});
Object.defineProperty(b,'dischargingTime',{get:()=>Infinity});
Object.defineProperty(b,'level',{get:()=>1});
return b;});};}
"##
        .to_string()
    }

    fn fonts_spoof(&self) -> String {
        r##"document.fonts&&(document.fonts.query=function(){return Promise.resolve([]);});
"##
        .to_string()
    }

    fn timezone_spoof(&self) -> String {
        r##"const _orig_GET=Intl.DateTimeFormat.prototype.resolvedOptions;
Intl.DateTimeFormat.prototype.resolvedOptions=function(){const o=_orig_GET.call(this);o.timeZone='America/New_York';return o;};
Date.prototype.getTimezoneOffset=function(){return 300;};
"##.to_string()
    }

    fn geolocation_spoof(&self) -> String {
        r##"navigator.geolocation.getCurrentPosition=function(s,e,o){
s({coords:{latitude:40.7128,longitude:-74.0060,altitude:0,accuracy:10,altitudeAccuracy:10,heading:0,speed:0}});};
navigator.geolocation.watchPosition=function(s,e,o){
s({coords:{latitude:40.7128,longitude:-74.0060,altitude:0,accuracy:10,altitudeAccuracy:10,heading:0,speed:0}});return 1;};
"##.to_string()
    }

    fn performance_spoof(&self) -> String {
        r##"const _orig_now=performance.now.bind(performance);
performance.now=function(){const t=_orig_now();const drift=0.01*(Math.sin(Date.now()*0.01)+Math.cos(Date.now()*0.05));return t+drift;};
"##.to_string()
    }

    fn chrome_runtime_spoof(&self) -> String {
        r##"if(!window.chrome){window.chrome={};}
window.chrome.runtime={id:'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'};
"##
        .to_string()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. TLS FINGERPRINT (B Map: JA3 profile → curl args)
// ─────────────────────────────────────────────────────────────────────────────

/// JA3 fingerprint emulation via TLS cipher suite selection in curl.
/// Obscura uses wreq for Chrome TLS profile; webbfold uses curl, so we pass
/// cipher suite preference flags.
#[derive(Debug, Clone)]
pub struct TlsProfile {
    pub ciphers: String,
    pub curves: String,
    pub sigalgs: String,
}

impl TlsProfile {
    pub fn chrome_145() -> Self {
        Self {
            ciphers: "TLS_AES_128_GCM_SHA256:TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES256-GCM-SHA384:ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-CHACHA20-POLY1305:ECDHE-RSA-CHACHA20-POLY1305:ECDHE-RSA-AES128-SHA:ECDHE-RSA-AES256-SHA:AES128-GCM-SHA256:AES256-GCM-SHA384:AES128-SHA:AES256-SHA".to_string(),
            curves: "X25519:secp256r1:secp384r1".to_string(),
            sigalgs: "ecdsa_secp256r1_sha256:rsa_pss_rsae_sha256:rsa_pkcs1_sha256:ecdsa_secp384r1_sha384:rsa_pss_rsae_sha384:rsa_pkcs1_sha384:rsa_pss_rsae_sha512:rsa_pkcs1_sha512".to_string(),
        }
    }

    pub fn curl_args(&self) -> Vec<String> {
        vec![
            format!("--ciphers={}", self.ciphers),
            format!("--curves={}", self.curves),
        ]
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. PROFILE ROTATION (B Map: profile index → StealthConfig)
// ─────────────────────────────────────────────────────────────────────────────

/// Obscura rotates between 8 Chrome profiles to distribute fingerprinting risk.
/// B Map: each profile is a different Chrome version.
fn chrome_profile(n: usize) -> (u64, u64, u64, u64) {
    match n % 8 {
        0 => (145, 0, 0, 0),
        1 => (144, 0, 0, 0),
        2 => (143, 0, 0, 0),
        3 => (142, 0, 0, 0),
        4 => (146, 0, 0, 0),
        5 => (145, 0, 0, 1),
        6 => (144, 0, 0, 1),
        7 => (143, 0, 0, 1),
        _ => (145, 0, 0, 0),
    }
}

pub fn rotated_profile(time_seed: u64) -> StealthConfig {
    let profile_id = time_seed as usize % 8;
    let (maj, min, build, patch) = chrome_profile(profile_id);
    let mut cfg = StealthConfig::new();
    cfg.chrome_major = maj;
    cfg.chrome_minor = min;
    cfg.chrome_build = build;
    cfg.chrome_patch = patch;
    cfg
}
