//! webfold stealth — browser fingerprint spoofing configuration and script injection.
//!
//! Replaces individual builder methods with unified configuration flags and scripts:
//!   - canvas, webgl, audio, webrtc spoofing
//!   - navigator property overrides (webdriver, plugins, platform)
//!   - profile rotation
//!
//! Data structures:
//!   Presence set / HashSet     = active spoof flags
//!   Key-value map / Table      = profile rotation mapping
//!   Append-only accumulator    = injected script body fragments
//!   Interception graph         = request handler chains

// ─────────────────────────────────────────────────────────────────────────────
// §1. STEALTH FLAGS (Presence set)
// ─────────────────────────────────────────────────────────────────────────────

/// Each flag is a presence toggle in the active spoof set.
impl apeiron::map::hashtrinity::Coord for StealthFlag {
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
    // Presence set: which spoofs are active
    pub enabled_flags: apeiron::map::hashtrinity::Table<StealthFlag, bool>,
    // Chrome version profile (Obscura's profile rotation)
    pub chrome_major: u64,
    pub chrome_minor: u64,
    pub chrome_build: u64,
    pub chrome_patch: u64,
    // Platform string
    pub platform: String,
    // Custom script fragments injected into each page
    pub custom_scripts: Vec<String>,
}

impl Default for StealthConfig {
    fn default() -> Self {
        Self {
            enabled_flags: apeiron::map::hashtrinity::Table::new(),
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

    // Presence set: set the flag, idempotent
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

    /// The client-hint and fetch-metadata headers a Chrome navigation carries, matching [`Self::user_agent`]: a Chrome
    /// `User-Agent` with no `sec-ch-ua` (or the reverse) is itself a tell. Empty when stealth is off.
    pub fn client_hint_headers(&self) -> Vec<(&'static str, String)> {
        if !self.is_enabled() {
            return Vec::new();
        }
        let v = self.chrome_major;
        let platform = match self.platform.as_str() {
            "Win32" | "Windows" => "Windows",
            "MacIntel" | "Mac" => "macOS",
            _ => "Linux",
        };
        vec![
            (
                "sec-ch-ua",
                format!(
                    "\"Chromium\";v=\"{v}\", \"Google Chrome\";v=\"{v}\", \"Not=A?Brand\";v=\"24\""
                ),
            ),
            ("sec-ch-ua-mobile", "?0".to_string()),
            ("sec-ch-ua-platform", format!("\"{platform}\"")),
            ("Sec-Fetch-Dest", "document".to_string()),
            ("Sec-Fetch-Mode", "navigate".to_string()),
            ("Sec-Fetch-Site", "none".to_string()),
            ("Sec-Fetch-User", "?1".to_string()),
        ]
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

    // ── The spoof scripts (Presence set → JS string generation) ──

    /// Generate all enabled stealth injection scripts — collapse of Obscura's ×3
    /// `page.evaluate()` patterns into one script block.
    /// Returns the JS to inject via `--eval` or into the HTML head.
    pub fn injection_script(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        parts.push(
            r#"(()=>{
// ── Native Function Cloaking (_markNative) ──
const _nativeFns = new Set();
const _origToString = Function.prototype.toString;
function _markNative(fn) {
    if (typeof fn === 'function') { _nativeFns.add(fn); }
    return fn;
}
Function.prototype.toString = function toString() {
    if (_nativeFns.has(this)) {
        return `function ${this.name || ''}() { [native code] }`;
    }
    return _origToString.call(this);
};
_markNative(Function.prototype.toString);
"#
            .to_string(),
        );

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

        // Custom script fragments injected into page
        for script in &self.custom_scripts {
            parts.push(script.clone());
        }

        parts.push("})();".to_string());
        parts.join("\n")
    }

    fn navigator_spoof(&self) -> String {
        let ua_plat = if self.platform.contains("Win") {
            "Windows"
        } else {
            "macOS"
        };
        format!(
            r##"try {{
    const wdGetter = _markNative(function webdriver() {{ return undefined; }});
    Object.defineProperty(navigator, 'webdriver', {{
        get: wdGetter,
        enumerable: true,
        configurable: true
    }});
}} catch(e) {{}}

try {{
    const pluginsGetter = _markNative(function plugins() {{
        return [
            {{ name: 'Chrome PDF Plugin', filename: 'internal-pdf-viewer' }},
            {{ name: 'Chrome PDF Viewer', filename: 'mhjfbmdgcfjbbpaeojofohoefgiehjai' }},
            {{ name: 'Native Client', filename: 'internal-nacl-plugin' }}
        ];
    }});
    Object.defineProperty(navigator, 'plugins', {{ get: pluginsGetter, enumerable: true, configurable: true }});
}} catch(e) {{}}

try {{
    const langGetter = _markNative(function languages() {{ return ['en-US', 'en']; }});
    Object.defineProperty(navigator, 'languages', {{ get: langGetter, enumerable: true, configurable: true }});
}} catch(e) {{}}

try {{
    const platGetter = _markNative(function platform() {{ return '{platform}'; }});
    Object.defineProperty(navigator, 'platform', {{ get: platGetter, enumerable: true, configurable: true }});
}} catch(e) {{}}

try {{
    const uaData = {{
        brands: [
            {{ brand: 'Chromium', version: '{major}' }},
            {{ brand: 'Google Chrome', version: '{major}' }},
            {{ brand: 'Not-A.Brand', version: '24' }}
        ],
        mobile: false,
        platform: '{ua_plat}',
        getHighEntropyValues: _markNative(function getHighEntropyValues(hints) {{
            return Promise.resolve({{
                architecture: 'x86',
                bitness: '64',
                brands: [
                    {{ brand: 'Chromium', version: '{major}' }},
                    {{ brand: 'Google Chrome', version: '{major}' }},
                    {{ brand: 'Not-A.Brand', version: '24' }}
                ],
                mobile: false,
                model: '',
                platform: '{ua_plat}',
                platformVersion: '10.0.0',
                uaFullVersion: '{major}.0.0.0'
            }});
        }})
    }};
    Object.defineProperty(navigator, 'userAgentData', {{
        get: _markNative(function userAgentData() {{ return uaData; }}),
        enumerable: true,
        configurable: true
    }});
}} catch(e) {{}}
"##,
            platform = self.platform,
            major = self.chrome_major,
            ua_plat = ua_plat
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
        r##"try {
    if (!window.chrome) { window.chrome = {}; }
    window.chrome.runtime = { id: 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' };
    window.chrome.loadTimes = _markNative(function loadTimes() {
        return {
            requestTime: Date.now() / 1000 - 0.5,
            startLoadTime: Date.now() / 1000 - 0.4,
            commitLoadTime: Date.now() / 1000 - 0.2,
            finishDocumentLoadTime: Date.now() / 1000 - 0.1,
            finishLoadTime: Date.now() / 1000,
            firstPaintTime: Date.now() / 1000 - 0.15,
            firstPaintAfterLoadTime: 0,
            navigationType: 'Other',
            wasFetchedViaSpdy: true,
            wasNpnNegotiated: true,
            npnNegotiatedProtocol: 'h2',
            wasAlternateProtocolAvailable: false,
            connectionInfo: 'h2'
        };
    });
    window.chrome.csi = _markNative(function csi() {
        return {
            startE: Date.now() - 500,
            onloadT: Date.now() - 100,
            pageT: 400.5,
            tran: 15
        };
    });
} catch(e) {}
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

// ─────────────────────────────────────────────────────────────────────────────
// §4. ANTI-BOT & CHALLENGE CLASSIFICATION (Clay's WA-2 & WA-3)
// ─────────────────────────────────────────────────────────────────────────────

pub mod challenge {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ChallengeType {
        CloudflareTurnstile,
        CloudflareIuam,
        RecaptchaV2,
        RecaptchaV3,
        HCaptcha,
        AwsWaf,
        DataDome,
        PerimeterX,
        RateLimit,
        GenericBotWall,
    }

    impl ChallengeType {
        pub fn as_str(&self) -> &'static str {
            match self {
                Self::CloudflareTurnstile => "cloudflare_turnstile",
                Self::CloudflareIuam => "cloudflare_iuam",
                Self::RecaptchaV2 => "recaptcha_v2",
                Self::RecaptchaV3 => "recaptcha_v3",
                Self::HCaptcha => "hcaptcha",
                Self::AwsWaf => "aws_waf",
                Self::DataDome => "datadome",
                Self::PerimeterX => "perimeterx",
                Self::RateLimit => "rate_limit",
                Self::GenericBotWall => "generic_bot_wall",
            }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum BlockClassification {
        Clean,
        Empty,
        Blocked {
            challenge: ChallengeType,
            status: u16,
            detail: String,
        },
    }

    impl BlockClassification {
        pub fn format_diagnostic(&self, url: &str) -> String {
            match self {
                Self::Clean => format!("[webfold: clean] Content extracted successfully from {url}"),
                Self::Empty => format!(
                    "[webfold: empty_content] No substantive content extracted from {url}\n  Reason: Body text is thin (< 50 words) and no hydration payload was detected.\n  Resolution: Target may require client-side JavaScript execution via headless browser."
                ),
                Self::Blocked {
                    challenge,
                    status,
                    detail,
                } => format!(
                    "[webfold: blocked] {} challenge detected at {url} (HTTP {status})\n  Detail: {detail}\n  Resolution: Target requires stealth headless browser escalation or residential proxy routing.",
                    challenge.as_str()
                ),
            }
        }
    }

    /// Detects if an HTTP response represents an anti-bot challenge interstitial.
    pub fn detect_challenge(
        status: u16,
        html: &str,
        headers: &[(String, String)],
    ) -> Option<ChallengeType> {
        let lower = html.to_ascii_lowercase();

        // 1. Rate limiting (HTTP 429 or explicit rate limit headers/phrases)
        if status == 429 {
            return Some(ChallengeType::RateLimit);
        }
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("retry-after") && (status == 429 || status == 503) {
                return Some(ChallengeType::RateLimit);
            }
            if k.eq_ignore_ascii_case("cf-mitigated") && v.eq_ignore_ascii_case("challenge") {
                return Some(ChallengeType::CloudflareTurnstile);
            }
        }

        // Check specific known challenge signatures
        if lower.contains("challenges.cloudflare.com/turnstile")
            || lower.contains("cf-turnstile")
            || lower.contains("challenge-running")
            || lower.contains("turnstile.render")
        {
            return Some(ChallengeType::CloudflareTurnstile);
        }

        if lower.contains("hcaptcha.com/1/api.js")
            || lower.contains("assets.hcaptcha.com")
            || lower.contains("h-captcha")
            || (lower.contains("data-sitekey") && lower.contains("hcaptcha"))
        {
            return Some(ChallengeType::HCaptcha);
        }

        if lower.contains("recaptcha/api.js?render=") || lower.contains("grecaptcha.execute") {
            return Some(ChallengeType::RecaptchaV3);
        }

        if lower.contains("google.com/recaptcha/api.js")
            || lower.contains("g-recaptcha")
            || lower.contains("grecaptcha.render")
        {
            return Some(ChallengeType::RecaptchaV2);
        }

        if lower.contains("geo.captcha-delivery.com")
            || lower.contains("datadome.js")
            || lower.contains("datadome")
        {
            if status == 403 || status == 200 && lower.contains("captcha-delivery") {
                return Some(ChallengeType::DataDome);
            }
        }

        if lower.contains("awswaf") || lower.contains("aws-waf-token") || lower.contains("waf.aws")
        {
            return Some(ChallengeType::AwsWaf);
        }

        if lower.contains("client.perimeterx.net")
            || lower.contains("px-captcha")
            || lower.contains("_px3")
            || lower.contains("perimeterx")
        {
            return Some(ChallengeType::PerimeterX);
        }

        // Cloudflare IUAM & DDOS-Guard
        if lower.contains("just a moment...")
            || lower.contains("just a moment")
            || lower.contains("checking your browser")
            || lower.contains("cf-browser-verification")
            || lower.contains("cf_chl_opt")
            || lower.contains("attention required! | cloudflare")
            || lower.contains("ddos-guard")
        {
            return Some(ChallengeType::CloudflareIuam);
        }

        // Generic 403/503 bot-wall
        if status == 403 || status == 503 {
            if lower.contains("access denied")
                || lower.contains("bot detection")
                || lower.contains("security check")
                || lower.contains("block")
            {
                return Some(ChallengeType::GenericBotWall);
            }
        }

        None
    }

    /// Classifies a page's response into `Clean`, `Empty`, or `Blocked`.
    ///
    /// Avoids false positives by verifying content density: an article with hundreds
    /// of words discussing CAPTCHAs is NOT classified as a challenge block, even if
    /// the text mentions "recaptcha" or "turnstile".
    pub fn classify_response(
        status: u16,
        html: &str,
        headers: &[(String, String)],
        extracted_word_count: usize,
    ) -> BlockClassification {
        let lower = html.to_ascii_lowercase();

        // Detect challenge marker
        let detected = detect_challenge(status, html, headers);

        if let Some(challenge) = detected {
            // If status is 403, 429, or 503, any detected challenge is an unconditional block
            if status == 403 || status == 429 || status == 503 {
                return BlockClassification::Blocked {
                    challenge,
                    status,
                    detail: format!("Status {} challenge: {}", status, challenge.as_str()),
                };
            }

            // If status is 200, only treat as blocked if it is a genuine interstitial
            // (i.e. very low legitimate body content < 60 words, or dedicated challenge title)
            let is_dedicated_title = lower.contains("<title>just a moment")
                || lower.contains("<title>attention required")
                || lower.contains("<title>security check")
                || lower.contains("<title>access denied")
                || lower.contains("<title>challenge");

            if extracted_word_count < 60 || is_dedicated_title {
                return BlockClassification::Blocked {
                    challenge,
                    status,
                    detail: format!("HTTP 200 interstitial challenge: {}", challenge.as_str()),
                };
            }
        }

        // Check for empty body
        if extracted_word_count == 0 {
            if status == 403 || status == 503 {
                return BlockClassification::Blocked {
                    challenge: ChallengeType::GenericBotWall,
                    status,
                    detail: format!("HTTP {} empty body denial", status),
                };
            }
            return BlockClassification::Empty;
        }

        BlockClassification::Clean
    }

    /// Convenience checker for `looks_like_challenge` used in `flaresolverr.rs` and `webfold_mcp.rs`.
    pub fn is_challenge_page(status: u16, html: &str) -> bool {
        (status == 403 || status == 503 || status == 429)
            && detect_challenge(status, html, &[]).is_some()
    }
}

pub use challenge::*;
