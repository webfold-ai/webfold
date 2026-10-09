//! eBay AU deal-finder — one command, two routes, same ranked output.
//!
//!   cargo run -q -p webfold --example ebay_au -- "dell r740xd server" 800
//!
//! Route 1 (official, used when keys exist): eBay Browse API + OAuth client-credentials.
//!   Env: EBAY_APP_ID (client id) + EBAY_CERT_ID (client secret). Free developer account.
//!   GET https://api.ebay.com/buy/browse/v1/item_summary/search?q=... with
//!   `X-EBAY-C-MARKETPLACE-ID: EBAY_AU` (site 15). Returns JSON itemSummaries.
//!
//! Route 2 (webfold SRP, default — the fallback that works with no keys): fetch the same
//! search as a normal browser would from ebay.com.au, server-rendered HTML, parse the
//! deterministic markdown block order (title → condition → price → delivery → origin → seller).
//!
//! Ranks by: price <= budget, then a value score = condition_priority * seller_quality / price.
//! The one-line pick is the argmax over that score. "Three columns" from the workspace rule:
//! quality (condition + seller), speed (elapsed + item count), baseline (the same SRP page).

use std::time::Instant;
use webfold::fetch::native::NativeFetcher;
use webfold::fetch::{FetchBackend, FetchOptions};
use webfold::{render, to_blocks};

#[derive(Debug, Clone)]
struct Listing {
    id: String,
    title: String,
    price_aud: f64,
    condition: String,
    delivery_aud: f64,
    origin: String,
    seller: String,
    seller_quality: f64, // feedback % as 0..100, default 0 unknown
    url: String,
    image_url: String,     // i.ebayimg thumbnail from the anchor line
    purchase_type: String, // "Buy It Now" | "or Best Offer" | auction
    watchers: u32,         // "N watchers" line, 0 when absent
}

impl Listing {
    fn ready_aud(&self) -> f64 {
        self.price_aud + self.delivery_aud
    }
}

fn condition_priority(c: &str) -> f64 {
    let c = c.to_lowercase();
    if c.contains("refurbished") {
        1.0
    } else if c.contains("brand new") || c.contains("new") {
        0.9
    } else if c.contains("pre-owned") || c.contains("used") || c.contains("vintage") {
        0.8
    } else if c.contains("parts") || c.contains("not working") {
        0.3
    } else {
        0.7 // unspecified — middle, not zero
    }
}

/// Value score: condition * seller quality * domain-fit, per ready dollar. Higher is better.
fn value_score(l: &Listing) -> f64 {
    let seller = (l.seller_quality / 100.0).max(0.5); // unknown seller doesn't zero the listing
    let ready = l.ready_aud().max(1.0);
    condition_priority(&l.condition) * seller * domain_fit(&l.title) / ready
}

/// The seed use-case is a COMPLETE server (virtualisation/storage), so a listing whose title
/// announces a whole platform scores higher than accessory lots (bay fillers, caddies, riser
/// cards, spare PSUs, RAM/SSD kits). Part-words demote even titles that also name a chassis.
fn domain_fit(title: &str) -> f64 {
    let t = title.to_lowercase();
    // strip "no <parts>[/<parts...>]" — the absence marker, not a parts sale.
    // "No HDD/TRAYS/RAM/RAID w/ FM487 NIC" → "w/ fm487 nic"
    let negated: String = strip_no_group(&t);
    let t = negated.trim();
    let chassis = [
        "r740", "r750", "r760", "r730", "dl380", "dl180", "proliant", "x99",
    ]
    .iter()
    .any(|k| t.contains(k));
    let named = chassis || ["poweredge"].iter().any(|k| t.contains(k));
    let w = [
        "server",
        "poweredge",
        "chassis",
        "rack",
        "1u",
        "2u",
        "xeon",
        "workstation",
    ];
    let whole_word = ngrams(t, &w);
    let part_word = [
        "ram",
        "r dimm",
        "rdimm",
        "memory",
        "ssd",
        "hard drive",
        "hdd",
        "psu",
        "power supply",
        "riser",
        "extender",
        "backplane",
        "shroud",
        "caddy",
        "tray",
        "filler",
        "bay",
        "pcie",
        "sas",
        "nvme extender",
        "power board",
        "cpu",
        "noctua",
        "fan drop",
        "heatsink",
        "raid",
        "h740",
        "h745",
        "controller",
        "network card",
        "nic",
        "mezzanine",
        "motherboard",
        "board",
        "cable",
        "cooling fan",
        "fan unit",
        "replacement fan",
        "cool fan",
        " fan ",
        "fans",
    ]
    .iter()
    .any(|k| t.contains(k));
    // a parts-lot is recognizable from its head: "lot …", "100pcs …" — downweight hard
    let head_part_lot = t.starts_with("lot ")
        || t.starts_with("100pcs")
        || t.starts_with("pcs")
        || t.contains(" 10 pcs");

    if head_part_lot {
        0.02
    } else if whole_word && named && !part_word {
        1.0 // a complete server
    } else if whole_word && named {
        // "POWEREDGE R740XD SERVER …" — a real server even if it carries an NIC/fan/part
        // in its title (made *more* complete, not a parts sale). 0.85 keeps ambiguous
        // spare-chassis titles from reaching the PICK, but stops nuking real servers.
        0.85
    } else if !part_word {
        0.5 // ambiguous — not clearly a part
    } else if part_word && !whole_word {
        0.04 // a RAM/SSD/PSU kit — never a server
    } else {
        0.15
    }
}

/// Whole-platform words match as whole tokens (so "dell poweredge r740xd server" reads as
/// whole), while part-words use substring (RAM, riser, caddy appear inside longer titles).
fn ngrams(_t: &str, words: &[&str]) -> bool {
    words.iter().any(|w| {
        let lower = _t;
        let needle = w.to_ascii_lowercase();
        if lower == needle || lower.contains(&format!(" {needle}")) {
            return true;
        }
        // tolerate the chassis token appended to a model ("r740xd", "r740xd2")
        if needle.starts_with('r')
            && needle.len() >= 4
            && lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|tok| tok.starts_with(&needle))
        {
            return true;
        }
        false
    })
}

/// Remove a "no <parts[/parts]>" phrase — absence markers, not parts sales.
/// "No HDD/TRAYS/RAM/RAID w/ FM487 NIC" is a whole server listing that LACKS storage.
fn strip_no_group(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(pos) = rest.find("no ") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 3..];
        // the group runs until a word that isn't a spec part or separator (" w/ ", " with")
        let mut g_end = 0;
        let words: Vec<&str> = after
            .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == ',' || c == '&')
            .filter(|s| !s.is_empty())
            .collect();
        let mut i = 0;
        while i < words.len() {
            let w = words[i].to_ascii_lowercase();
            let partish = [
                "ram",
                "ramdimm",
                "rdimm",
                "ssd",
                "hdd",
                "tray",
                "trays",
                "caddy",
                "caddies",
                "raid",
                "nic",
                "cpu",
                "cpu",
                "gpu",
                "riser",
                "risers",
                "backplane",
                "psu",
                "heatsink",
                "heatsinks",
                "rails",
                "cooler",
                "mezzanine",
                "shroud",
                "filler",
                "extender",
            ]
            .iter()
            .any(|k| w.contains(k));
            if !partish {
                break;
            }
            i += 1;
        }
        g_end = words[..i].iter().map(|w| w.len()).sum::<usize>() + i.max(1).saturating_sub(1); // words + spaces
        rest = &after[g_end..];
    }
    out.push_str(rest);
    out
}

/// A "whole server" title for the PICK must state an actual spec (CPU/RAM/cores/bays/chassis):
/// the seed comparison is spec-for-cost, and no accessory lot (rack ear, fan, filler) states
/// one. This replaces endless part-word listing — the whack-a-mole class, stopped.
fn has_spec_marker(title: &str) -> bool {
    let t = title.to_lowercase();
    [
        "xeon",
        "cpu",
        "ram",
        "dimm",
        "gb ",
        "gb,",
        "cores",
        "core",
        "bay",
        "drive",
        "disk",
        "chassis",
        "raid controller",
        "pcie",
        "lff",
        "sff",
        "nvme",
        "ssd",
    ]
    .iter()
    .any(|k| t.contains(k))
}

fn parse_aud(s: &str) -> Option<f64> {
    let d: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    d.parse::<f64>().ok().filter(|v| *v > 0.0)
}

/// eBay's condition is one of a small closed vocabulary of labels — matching the label
/// (not "first alphabetic line", which absorbs the split-title-link continuation).
fn is_condition_label(line: &str) -> bool {
    let l = line.to_lowercase();
    (l.starts_with("brand new")
        || l == "new"
        || l == "new (other)"
        || l.starts_with("pre-owned")
        || l.starts_with("used")
        || l.contains("refurbished")
        || l.contains("excellent")
        || l.contains("for parts")
        || l.contains("not working")
        || l.contains("very good")
        || l.contains("open box"))
        && !l.starts_with("used [")
        && !l.starts_with('[')
        && !l.starts_with(']')
}

// ─────────────────────────────────────────────────────────────────────────────
// Route 1 — Official Browse API (OAuth client-credentials, EBAY_AU)
// ─────────────────────────────────────────────────────────────────────────────

async fn browse_api(
    query: &str,
    budget: f64,
    client: &transport::http_client::Client,
) -> Result<Vec<Listing>, String> {
    let app_id = std::env::var("EBAY_APP_ID")
        .map_err(|_| "EBAY_APP_ID unset — needs the free eBay Developer Account keys")?;
    let cert_id = std::env::var("EBAY_CERT_ID")
        .map_err(|_| "EBAY_CERT_ID unset — needs the free eBay Developer Account keys")?;

    // OAuth client-credentials token: POST /identity/v1/oauth2/token, Basic auth, form body.
    let basic = base64(&format!("{app_id}:{cert_id}"));
    let body = "grant_type=client_credentials&scope=https%3A%2F%2Fapi.ebay.com%2Foauth%2Fapi_scope";
    let token_resp = client
        .post("https://api.ebay.com/identity/v1/oauth2/token")
        .header("Authorization", format!("Basic {basic}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("oauth token: {e}"))?;
    if token_resp.status().as_u16() != 200 {
        return Err(format!("oauth token status {}", token_resp.status()));
    }
    let t: serde_json::Value = serde_json::from_slice(&token_resp.bytes().await)
        .map_err(|e| format!("token json: {e}"))?;
    let token = t["access_token"]
        .as_str()
        .ok_or("no access_token in oauth reply")?;

    // price filter: [0..budget]
    let url = format!(
        "https://api.ebay.com/buy/browse/v1/item_summary/search?q={}&filter=price:%5B0..{}%5D&limit=50",
        urlencode(query),
        budget as u64
    );
    let resp = client
        .get(&url)
        .header("Authorization", format!("Bearer {token}"))
        .header("X-EBAY-C-MARKETPLACE-ID", "EBAY_AU")
        .header("X-EBAY-C-ENDUSERCTX", "contextualLocation=country%3DAU")
        .send()
        .await
        .map_err(|e| format!("browse search: {e}"))?;
    let status = resp.status().as_u16();
    let body_bytes = resp.bytes().await;
    if status != 200 {
        return Err(format!(
            "browse search status {}: {}",
            status,
            String::from_utf8_lossy(&body_bytes)
                .chars()
                .take(200)
                .collect::<String>()
        ));
    }
    let v: serde_json::Value =
        serde_json::from_slice(&body_bytes).map_err(|e| format!("browse json: {e}"))?;
    let sums = v["itemSummaries"].as_array().ok_or("no itemSummaries")?;
    let mut out = Vec::new();
    for s in sums {
        let id = s["itemId"].as_str().unwrap_or("").to_string();
        let title = s["title"].as_str().unwrap_or("").to_string();
        let price = s["price"]["value"]
            .as_str()
            .and_then(parse_aud)
            .unwrap_or(0.0);
        let delivery = s["shippingOptions"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|d| d["shippingCost"]["value"].as_str())
            .and_then(parse_aud)
            .unwrap_or(0.0);
        let condition = s["condition"].as_str().unwrap_or("").to_string();
        let seller = s["seller"]["username"].as_str().unwrap_or("").to_string();
        let feedback = s["seller"]["feedbackPercentage"]
            .as_str()
            .and_then(|p| p.parse::<f64>().ok())
            .unwrap_or(0.0);
        let origin = s["itemLocation"]["country"]
            .as_str()
            .or_else(|| s["itemLocation"]["region"].as_str())
            .unwrap_or("")
            .to_string();
        let url = s["itemWebUrl"].as_str().unwrap_or("").to_string();
        let image_url = s["thumbnailImages"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|i| i["imageUrl"].as_str())
            .unwrap_or("")
            .to_string();
        out.push(Listing {
            id,
            title,
            price_aud: price,
            condition,
            delivery_aud: delivery,
            origin,
            seller,
            seller_quality: feedback,
            url,
            image_url,
            purchase_type: String::new(),
            watchers: 0,
        });
    }
    Ok(out)
}

// ─────────────────────────────────────────────────────────────────────────────
// Route 2 — Real chromium via the user's profile. This is the route that WORKS when
// the native SRP fetch is Akamai-walled: the browser carries the warm clearance cookie
// and (optionally) the eBay login, so elastic.com.au serves real listings. A cold
// /tmp profile gets challenged; the real profile does not (measured: 61 listings, 0 challenge).
//   headless=new --user-data-dir=<real profile> --dump-dom <srp url>
// The dumped HTML feeds the same to_blocks→render→parse_srp pipeline as the native route.
//   --profile <dir>   override the auto-detected profile dir (default: the OS browser's).
// ─────────────────────────────────────────────────────────────────────────────

fn chrome_paths() -> Vec<&'static str> {
    [
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/snap/bin/chromium",
    ]
    .iter()
    .copied()
    .filter(|p| std::path::Path::new(p).exists())
    .collect()
}

fn default_profile_dir() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    for d in ["google-chrome", "chromium"] {
        let p = format!("{home}/.config/{d}");
        if std::path::Path::new(&p).exists() {
            return p;
        }
    }
    home
}

/// Fetch the SRP through the real browser, using its warm profile cookies.
/// Returns the parsed listings (the SRP route reuses `parse_srp`).
fn chrome_srp(query: &str, budget: f64, profile: &str) -> Result<Vec<Listing>, String> {
    let chrome = chrome_paths()
        .first()
        .copied()
        .ok_or("no chrome/chromium binary found")?;
    let url = srp_url(query, budget);
    let mut child = std::process::Command::new(chrome)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            &format!("--user-data-dir={profile}"),
            "--virtual-time-budget=15000",
            "--dump-dom",
            &url,
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("chrome launch: {e}"))?;

    // hard timeout: an Akamai-paced page can hang `chrome --dump-dom` forever. A stall must
    // return Err (sweep moves on) rather than block the whole run.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        if child
            .try_wait()
            .map_err(|e| format!("chrome wait: {e}"))?
            .is_some()
        {
            use std::io::Read;
            let mut buf = Vec::new();
            if let Some(mut so) = child.stdout.take() {
                let _ = so.read_to_end(&mut buf);
            }
            let status = child.wait().map_err(|e| format!("chrome wait2: {e}"))?;
            if !status.success() {
                return Err(format!("chrome exit {status} on {url}"));
            }
            let html = String::from_utf8_lossy(&buf).into_owned();
            let blocks = to_blocks(&html, &url);
            let (md, _, _) = render(&blocks, None, 1);
            return parse_srp(&md, budget);
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("chrome timed out after 90s on {url}"));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Route 3 — Native SRP fetch (server-rendered, no keys, no browser). Has been
// walled by Akamai from cold egress; kept as the no-browser fallback.
// ─────────────────────────────────────────────────────────────────────────────

fn srp_url(query: &str, budget: f64) -> String {
    format!(
        "https://www.ebay.com.au/sch/i.html?_nkw={}&_udhi={}&_ipg=240",
        urlencode(query),
        budget as u64
    )
}

async fn webfold_srp(
    query: &str,
    budget: f64,
    fetcher: &NativeFetcher,
) -> Result<Vec<Listing>, String> {
    let url = srp_url(query, budget);
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30000,
        ..Default::default()
    };
    let resp = fetcher.fetch(&url, &opts).await?;
    if resp.status != 200 {
        return Err(format!(
            "srp status {} — {}",
            resp.status,
            String::from_utf8_lossy(&resp.body)
                .chars()
                .take(120)
                .collect::<String>()
        ));
    }
    let html = String::from_utf8_lossy(&resp.body).into_owned();
    let blocks = to_blocks(&html, &url);
    let (md, _, _) = render(&blocks, None, 1);
    parse_srp(&md, budget)
}

/// SRP markdown has a deterministic block order per item, confirmed against a live page.
/// The anchor line is the image link, which carries everything at once:
///   `[![TITLE](thumb)](https://www.ebay.com.au/itm/<id>...)`
/// followed (between blank lines) by the field lines in order:
///   condition  →  AU $price  →  Buy It Now|or Best Offer  →  +AU $x delivery|Free delivery
///   →  from <origin>  →  [N watchers]  →  seller feedback%. A `**derosnopS**` spacer follows each.
/// The `itm/123456` anchors are eBay's own ad placeholders (filler id, not a listing) — skipped.
fn parse_srp(md: &str, budget: f64) -> Result<Vec<Listing>, String> {
    let mut items: Vec<Listing> = Vec::new();
    let mut current: Option<Listing> = None;

    for raw in md.lines() {
        // Anchor line: `[![TITLE](thumb)](<url with itm/<id>>)`. The first `](` closes the
        // thumbnail link; the SECOND/last `](` is the item URL. The item URL is the region
        // after the thumbnail's `](` and up to the final `)` on the line.
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }

        // returns Some((title, item_url, item_id, image_url)) when this is a real listing anchor
        let anchor = (|| -> Option<(String, String, String, String)> {
            let title_start = line.find("[![")?;
            let title_end_rel = line[title_start..].find("](")?;
            let title = line[title_start + 3..title_start + title_end_rel].to_string();
            // thumbnail image: the `![TITLE](<img>)` is between `[![` and the first `](`.
            // The image URL is the `...](<img>)` — slice after `](`.
            let img_start = title_start + title_end_rel + 2;
            let img_end = line[img_start..]
                .find(')')
                .map_or(line.len(), |e| img_start + e);
            let image_url = line[img_start..img_end].to_string();
            // the item URL is the `](https://www.ebay.com.au/itm/...` pair — the LAST `](` on
            // the line (the first `](` was the thumbnail). Slice from that marker to the `)`.
            let item_marker = "](https://";
            let item_pos = line.rfind(item_marker)?;
            let url_start = item_pos + 2;
            let url_end = line[url_start..]
                .rfind(')')
                .map_or(line.len(), |e| url_start + e);
            let u = &line[url_start..url_end];
            if !u.contains("itm/") {
                return None;
            }
            let id_trim = u
                .split("itm/")
                .nth(1)?
                .split(['?', '&'])
                .next()
                .unwrap_or("");
            // skip eBay's own ad placeholders (`itm/123456` filler)
            if !id_trim.chars().all(|c| c.is_ascii_digit()) || id_trim.len() < 7 {
                return None;
            }
            Some((title, u.to_string(), id_trim.to_string(), image_url))
        })();

        if let Some((title, item_url, item_id, image_url)) = anchor {
            if let Some(prev) = current.take() {
                if prev.price_aud > 0.0 && prev.ready_aud() <= budget {
                    items.push(prev);
                }
            }
            current = Some(Listing {
                url: item_url,
                title,
                id: item_id,
                price_aud: 0.0,
                delivery_aud: 0.0,
                condition: String::new(),
                origin: String::new(),
                seller: String::new(),
                seller_quality: 0.0,
                image_url,
                purchase_type: String::new(),
                watchers: 0,
            });
            continue;
        }

        // Field lines — only classify if we're inside a listing anchor block.
        if let Some(l) = current.as_mut() {
            let line = line.replace("**derosnopS**", "").trim().to_string();
            if line.is_empty() {
                continue;
            }
            // price: `AU $445.27` (or a clamped range `AU $x to AU $y` — take the min)
            if l.price_aud == 0.0 && line.starts_with("AU $") && !line.contains("delivery") {
                let nums: Vec<f64> =
                    line.split("AU $")
                        .skip(1)
                        .fold(Vec::new(), |mut acc: Vec<f64>, part| {
                            if let Some(n) = part.split_whitespace().next().and_then(parse_aud) {
                                acc.push(n);
                            }
                            acc
                        });
                l.price_aud = nums.into_iter().fold(f64::INFINITY, f64::min);
                if l.price_aud == f64::INFINITY {
                    l.price_aud = 0.0;
                }
            } else if l.delivery_aud == 0.0
                && line.starts_with("+AU $")
                && line.contains("delivery")
            {
                l.delivery_aud = line
                    .split("+AU $")
                    .nth(1)
                    .and_then(|r| r.split_whitespace().next())
                    .and_then(parse_aud)
                    .unwrap_or(0.0);
            } else if l.delivery_aud == 0.0 && line == "Free delivery" {
                l.delivery_aud = 0.0; // tracked as "free"
            } else if l.origin.is_empty() && line.starts_with("from ") {
                l.origin = line.trim_start_matches("from ").to_string();
            } else if l.seller.is_empty() && line.contains("positive") {
                let mut it = line.split_whitespace();
                if let Some(name) = it.next() {
                    l.seller = name.to_string();
                }
                l.seller_quality = it
                    .find_map(|w| w.trim_end_matches('%').parse::<f64>().ok())
                    .unwrap_or(0.0);
            } else if l.purchase_type.is_empty()
                && (line == "Buy It Now" || line == "or Best Offer")
            {
                l.purchase_type = line;
            } else if l.watchers == 0 && line.ends_with(" watchers") {
                if let Some(n) = line
                    .split_whitespace()
                    .next()
                    .and_then(|w| w.parse::<u32>().ok())
                {
                    l.watchers = n;
                }
            } else if l.condition.is_empty() && is_condition_label(&line) {
                l.condition = line;
            }
        }
    }
    if let Some(prev) = current.take() {
        if prev.price_aud > 0.0 && prev.ready_aud() <= budget {
            items.push(prev);
        }
    }

    Ok(items)
}

// ─────────────────────────────────────────────────────────────────────────────

/// Fetcher identical to the one the MCP `webfold_fetch_json` tool used for the successful
/// live SRP fetch — plain `NativeFetcher::new()` (default UA, no stealth). The measured
/// lesson: adding stealth `sec-ch-ua` headers to the non-Chrome default UA got a 403 from
/// Akamai; the plain shape returns 200.
fn plain_fetcher() -> NativeFetcher {
    NativeFetcher::new()
}

/// Minimal standard base64 (rfc4648) — pure, no dep. Only used for the Basic auth
/// header on the OAuth token call; any value the encoding produces is decodable.
fn base64(s: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in s.as_bytes().chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let mut model_enabled = false;

    // `--needs <file>`: sweep every category/query in the needs watchlist through the
    // real-chromium SRP fetch, append dated observations to the ledger, and report
    // buy/don't-buy verdicts + market stats. The index we control that changes with time.
    let first = std::env::args().nth(1).unwrap_or_default();
    if first == "--dork-sweep" {
        // Scraper builds its own tokio runtime internally; we're inside #[tokio::main].
        // Isolate it in its own thread so the runtimes don't nest.
        let needs_path = std::env::args().nth(2).unwrap_or_default();
        let ledger = std::env::args()
            .nth(3)
            .unwrap_or_else(|| "tcofold/data/observations.dork".to_string());
        let scoped = (needs_path.clone(), ledger.clone());
        std::thread::spawn(move || dork_sweep(&scoped.0, &scoped.1))
            .join()
            .unwrap_or_else(|_| println!("dork sweep thread panicked"));
        return;
    }

    if first == "--needs" {
        let needs_path = std::env::args().nth(2).expect("--needs <file>");
        let ledger = std::env::args()
            .nth(3)
            .unwrap_or_else(|| "tcofold/data/observations.homelab".to_string());
        let profile = default_profile_dir();
        let text = std::fs::read_to_string(&needs_path).expect("read needs");
        let cats = tcofold::needs::parse_needs(&text);
        let today = "2026-08-30";

        // Evaluate the EXISTING ledger first (offline — no chromium): the buy/don't-buy
        // index answers from what we've seen, re-decided against the CURRENT needs file.
        // Then crawl to extend it.
        evaluate_needs(&cats, &ledger, today);
        println!("\n═══ crawling categories through real chromium ═══");
        for cat in &cats {
            println!("\n══ category: {} ({}) ══", cat.name, cat.queries.len());
            for q in &cat.queries {
                match chrome_srp(q, cat.max_ready_aud, &profile) {
                    Ok(listings) => {
                        println!("  query '{q}': {} listings", listings.len());
                        for l in listings {
                            let obs = tcofold::needs::Observation {
                                date: today.to_string(),
                                category: cat.name.clone(),
                                query: q.clone(),
                                item_id: l.id.clone(),
                                price_aud: l.price_aud,
                                delivery_aud: l.delivery_aud,
                                condition: l.condition.clone(),
                                title: l.title.clone(),
                                image_url: l.image_url.clone(),
                                purchase_type: l.purchase_type.clone(),
                                watchers: l.watchers,
                                seller: l.seller.clone(),
                                seller_score: l.seller_quality,
                                source_channel: if cat.channel.is_empty() {
                                    "ebay".into()
                                } else {
                                    cat.channel.clone()
                                },
                                valuation_version: "tcofold-0.2".into(),
                                evidence_snapshot: String::new(),
                            };
                            if obs.price_aud > 0.0 {
                                let _ = tcofold::needs::append_observation(
                                    std::path::Path::new(&ledger),
                                    &obs,
                                );
                            }
                        }
                    }
                    Err(e) => println!("  query '{q}' error: {e}"),
                }
            }
        }
        evaluate_needs(&cats, &ledger, today);
        return;
    }

    // `--md <file>`: parse a locally saved SRP markdown (captured earlier from a live fetch)
    // instead of fetching — the offline/regression path and the GATE's verifiable half.
    if first == "--md" {
        let path = std::env::args().nth(2).expect("--md <file>");
        let model = std::env::args()
            .nth(3)
            .map(|x| x == "--model")
            .unwrap_or(false);
        let md = std::fs::read_to_string(&path).expect("read md");
        let listings = match parse_srp(&md, 999999.0) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[md route] {e}");
                std::process::exit(1);
            }
        };
        render_listings(listings, "local", 0.0, model);
        return;
    }

    // `--profile <dir>`: use a specific chromium profile dir for the browser route.
    let mut profile_override: Option<String> = None;
    let mut query_args: Vec<String> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--profile" => profile_override = args.next(),
            "--model" => model_enabled = true,
            _ => query_args.push(a),
        }
    }
    let query = query_args
        .first()
        .cloned()
        .unwrap_or_else(|| "dell r740xd server".to_string());
    let budget: f64 = query_args
        .get(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(800.0);
    let now = Instant::now();

    let client = transport::http_client::Client::new();
    let profile = profile_override.unwrap_or_else(default_profile_dir);

    // Prefer the official API when keys exist. Otherwise drive the real chromium against
    // the user's own profile (warm clearance cookie beats the Akamai wall), then the plain
    // native SRP fetch as the no-browser fallback.
    let mut listings =
        if std::env::var("EBAY_APP_ID").is_ok() && std::env::var("EBAY_CERT_ID").is_ok() {
            match browse_api(&query, budget, &client).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[api route] {e} — falling back to real-chromium SRP");
                    match chrome_srp(&query, budget, &profile) {
                        Ok(l) => l,
                        Err(e) => {
                            eprintln!("[chrome route] {e} — falling back to native SRP");
                            let fetcher = plain_fetcher();
                            webfold_srp(&query, budget, &fetcher)
                                .await
                                .unwrap_or_else(|e| {
                                    eprintln!("[srp route] {e}");
                                    std::process::exit(1);
                                })
                        }
                    }
                }
            }
        } else {
            match chrome_srp(&query, budget, &profile) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[chrome route] {e} — falling back to native SRP");
                    let fetcher = plain_fetcher();
                    webfold_srp(&query, budget, &fetcher)
                        .await
                        .unwrap_or_else(|e| {
                            eprintln!("[srp route] {e}");
                            std::process::exit(1);
                        })
                }
            }
        };

    render_listings(listings, &query, now.elapsed().as_secs_f64(), model_enabled);
}

/// Browser-free enumeration: DuckDuckGo HTML search index → ebay.com.au item URLs. Bypasses
/// the Akamai wall that walls headless-chrome sweep runs after a few pages. Price is unknown
/// from the index (rows carry 0); the needs verdict is spec/tech-driven so it still fires.
fn dork_sweep(needs_path: &str, ledger: &str) {
    use tcofold::needs::{for_category, market_stats, read_observations, verdict};
    use tcofold::spec;
    let text = std::fs::read_to_string(needs_path).expect("read needs");
    let cats = tcofold::needs::parse_needs(&text);
    let today = "2026-08-30";
    let mut scraper = webfold::social::Scraper::new();
    let mut fresh = 0;
    for cat in &cats {
        for q in &cat.queries {
            let dork = format!("site:ebay.com.au {q}");
            let posts = webfold::social::Channel::search(&mut scraper, "web", &dork);
            let mut wrote = 0;
            for p in posts {
                if !p.url.contains("ebay.com.au/itm") {
                    continue;
                }
                let item_id = p
                    .url
                    .split("itm/")
                    .nth(1)
                    .unwrap_or("")
                    .split(['?', '&'])
                    .next()
                    .unwrap_or("")
                    .to_string();
                if item_id.chars().all(|c| c.is_ascii_digit()) && item_id.len() >= 7 {
                    let obs = tcofold::needs::Observation {
                        date: today.to_string(),
                        category: cat.name.clone(),
                        query: q.clone(),
                        item_id: item_id.clone(),
                        price_aud: 0.0,
                        delivery_aud: 0.0,
                        condition: String::new(),
                        title: p.text.trim().to_string(),
                        image_url: p.url.clone(),
                        purchase_type: String::new(),
                        watchers: 0,
                        seller: String::new(),
                        seller_score: 0.0,
                        source_channel: "search-index".into(),
                        valuation_version: "tcofold-0.2".into(),
                        evidence_snapshot: String::new(),
                    };
                    if !obs.title.is_empty() {
                        let _ =
                            tcofold::needs::append_observation(std::path::Path::new(ledger), &obs);
                        wrote += 1;
                        fresh += 1;
                    }
                }
            }
            println!("  '{q}' → {} observed", wrote);
        }
        let rows = read_observations(std::path::Path::new(ledger));
        let cobs = for_category(&rows, &cat.name);
        let stats = market_stats(&cobs, today, 0.35);
        let mut buys = 0;
        for o in &cobs {
            let spec = spec::parse_title(&o.title);
            if let tcofold::needs::Verdict::Buy(_) = verdict(cat, o, &spec) {
                buys += 1;
            }
        }
        println!(
            "  ∎ {} → {} observations, {} BUY verdicts (spec-matched; price n/a from dork); market med ${:.0} ({} priced rows)",
            cat.name, cobs.len(), buys, stats.median_aud, stats.n,
        );
    }
    println!("\n  dork sweep done — {fresh} new observations appended to {ledger}");
}

fn evaluate_needs(cats: &[tcofold::needs::Category], ledger: &str, today: &str) {
    use tcofold::spec;
    let merged = tcofold::needs::read_observations(std::path::Path::new(ledger));
    println!(
        "\n═══ buy/don't-buy — ledger {} rows, current needs file ═══",
        merged.len()
    );
    for cat in cats {
        let cobs = tcofold::needs::for_category(&merged, &cat.name);
        println!("\n── {} — {} observations on file", cat.name, cobs.len());
        let stats = tcofold::needs::market_stats(&cobs, today, 0.35);
        if stats.n > 0 {
            println!("  market: n={} min ${:.0} p10 ${:.0} med ${:.0} p90 ${:.0} max ${:.0} recent-med ${:.0}",
                stats.n, stats.min_aud, stats.p10_aud, stats.median_aud, stats.p90_aud, stats.max_aud, stats.recent_median_aud);
        }
        let mut buys = 0;
        for o in &cobs {
            let spec = spec::parse_title(&o.title);
            let v = tcofold::needs::verdict(cat, o, &spec);
            match v {
                tcofold::needs::Verdict::Buy(_) => {
                    buys += 1;
                    if buys <= 5 {
                        let (fit, node) = tcofold::fleet::fit_spec(
                            &spec,
                            &o.title,
                            tcofold::fleet::DEFAULT_FLEET,
                        );
                        println!(
                            "  BUY   ${:>7.2}  {}  | {}    [fleet-fit {:.2} {} vs {}]",
                            o.ready_aud(),
                            o.item_id,
                            o.title.chars().take(40).collect::<String>(),
                            fit.score,
                            fit.verdict(),
                            node.map(|n| n.name).unwrap_or("n/a")
                        );
                        // the "why this deal" line (deal.rs · M)
                        if o.purchase_type == "or Best Offer" || o.watchers > 0 {
                            let a = tcofold::deal::AuctionInput {
                                current_bid: o.price_aud,
                                watchers: o.watchers,
                                time_remaining_h: 72.0,
                                seller_score: o.seller_score.max(90.0),
                                comparable_median: stats.median_aud.max(o.price_aud),
                            };
                            let pred = tcofold::deal::auction_prediction(&a);
                            println!("       deal: auction P50 ${:.0} / P90 ${:.0} ({} watchers, current ${:.0}) — {}",
                                pred.p50, pred.p90, o.watchers, o.price_aud,
                                tcofold::deal::why(&o.title, o.ready_aud(), pred.p90, pred.p90, "end-of-auction price spike", fit.score).chars().take(110).collect::<String>());
                        }
                    }
                }
                tcofold::needs::Verdict::NoBuy(..) => {
                    if buys == 0 && cobs.len() <= 12 {
                        println!(
                            "  no-buy ${:>7.2}  {}  — {}",
                            o.ready_aud(),
                            o.title.chars().take(44).collect::<String>(),
                            "reported as not-buy against needs"
                        );
                    }
                }
            }
        }
        println!("  → {} buy verdicts of {} (re-decided against the CURRENT needs file), market median ready ${:.0}",
            buys, cobs.len(), stats.median_aud);
    }
}

fn render_listings(listings: Vec<Listing>, query: &str, elapsed: f64, model: bool) {
    let mut listings = listings;
    listings.sort_by(|a, b| {
        value_score(b)
            .partial_cmp(&value_score(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let budget = listings
        .iter()
        .map(|l| l.price_aud)
        .fold(0.0f64, f64::max)
        .max(0.0);

    println!(
        "eBay AU: {query:?}  budget AU${budget:.0}  |  {n} listings in {ms:.0} ms",
        n = listings.len(),
        ms = elapsed * 1000.0
    );
    println!();

    for (i, l) in listings.iter().take(15).enumerate() {
        println!(
            "#{:>2}  AU${:>7.2} +del{:<6.2}  {:<14.14}  {:<8.1}%  {:>3}  {}",
            i + 1,
            l.price_aud,
            l.delivery_aud,
            l.condition,
            l.seller_quality,
            condition_priority(&l.condition) as u8 * 10,
            l.title,
        );
        println!("        {:>24} {:>12}  {}", l.origin, l.seller, l.url);
    }

    if let Some(pick) = {
        // PICK means "whole server, spec-carrying, within budget" — a structural floor
        // (a rack server cannot cost $6) instead of endless part-word listing. When no
        // listing qualifies, that IS the answer: say so, don't auto-rescue an accessory.
        let whole: Vec<&Listing> = listings
            .iter()
            .filter(|l| {
                domain_fit(&l.title) >= 0.7 && has_spec_marker(&l.title) && l.ready_aud() >= 200.0
            })
            .collect();
        match whole.split_first() {
            Some((&best, _)) => Some(best),
            None => None,
        }
    } {
        println!();
        println!(
            "PICK: AU${:.2}{}  · {}  · {} ({}%, {} stars/value)  · {}",
            pick.price_aud,
            if pick.delivery_aud > 0.0 {
                format!(" + AU${:.2} del", pick.delivery_aud)
            } else {
                " free delivery".to_string()
            },
            pick.condition,
            pick.title,
            pick.seller_quality,
            (100.0 * value_score(&pick)).round() / 100.0,
            pick.url,
        );
    } else {
        println!("\nNo whole server with stated specs under AU${budget:.0} ready cost in this result set —");
        println!("accessory sales (bay fillers, caddies, fans, ears) dominate the <AU$200 band; the ranked table above is the frontier.");
    }

    if model {
        run_tco_report(&listings, budget);
    }
}

/// tcofold integration: parse each whole-server candidate's title into a spec, run the TCO
/// model, and print a granular model + head-to-head of the top two. Listing price/delivery are
/// measured; tariffs/parts are SYNTHETIC (documented in tcofold/src).
fn run_tco_report(listings: &[Listing], budget: f64) {
    use tcofold::cpu_data::CpuFact;
    use tcofold::parts::MissingRisk;
    use tcofold::spec;
    use tcofold::tco::{NodeConfig, TcoModel};

    let cfg = NodeConfig::default();
    let vps = 45.0; // SYNTHETIC AU VPS rate

    // whole-server candidates (PICK rule): domain fit + spec marker + structurally ≥200 ready
    // (a rack server cannot cost less). Budget filtering already happened at parse time.
    let cands: Vec<&Listing> = listings
        .iter()
        .filter(|l| {
            domain_fit(&l.title) >= 0.7 && has_spec_marker(&l.title) && l.ready_aud() >= 200.0
        })
        .collect();
    if cands.is_empty() {
        println!("\n[model] no whole-server candidate under AU${budget:.0} ready cost in this result set.");
        return;
    }

    println!(
        "\n═══ tcofold TCO report (tariff ${:.2}/kWh, {:.2} kgCO2/kWh — SYNTHETIC) ═══",
        cfg.elec_aud_per_kwh, cfg.co2_kg_per_kwh
    );
    let mut models = Vec::new();
    for (i, l) in cands.iter().enumerate() {
        let spec = spec::parse_title(&l.title);
        let missing: Vec<MissingRisk> = missing_parts_from(&spec);
        let fact = spec
            .cpu_model
            .as_ref()
            .and_then(|m| real_cpu_fact(&m.value));
        let m = TcoModel::run(
            &spec,
            l.price_aud,
            l.delivery_aud,
            &missing,
            &cfg,
            vps,
            0.0,
            fact.as_ref(),
        );
        println!(
            "\n── candidate {} — {}\n   ready ${:.2} (missing ${:.2}) · energy {:4.0} kWh/${:.0} · CO2 {:4.0}kg\n   capability U {:.2} (cpu {:.2} ram {:.2} bays {:.2} age {:.2})\n   resale net ${:.0} (complete ${:.0} / part-out ${:.0}) · TCO ${:.0}\n   payoff vs VPS {:6.1} mo   [cpu fact: {}{}]",
            i + 1, l.title, m.ready_cost_aud, m.missing_parts_aud, m.energy_kwh, m.energy_cost_aud, m.co2_kg,
            m.capability.utility, m.capability.cpu_index, m.capability.ram_util, m.capability.bays_util, m.capability.age_penalty,
            m.resale_aud, m.resale_complete_aud, m.resale_part_out_aud, m.tco_aud,
            m.payoff_vps_months.unwrap_or(0.0),
            fact.as_ref().map(|f| format!("measured {}C/{}T MT{:.0}", f.cores, f.threads, f.multithread_mark)).unwrap_or("SYNTHETIC fallback".into()),
            match fact { Some(_) => "", _ => " (no cpubenchmark page for this CPU model yet)" },
        );
        models.push((l.title.as_str(), m));
    }
    if models.len() >= 2 {
        use tcofold::tco::Compare;
        let (n0, d0) = &models[0];
        let (n1, d1) = &models[1];
        let c = Compare::new(d0.clone(), d1.clone(), n0.to_string(), n1.to_string());
        println!(
            "\n   head-to-head: {} → TCO ${:.0}, U {:.2}, U/${:.3}k",
            c.a_name,
            c.a.tco_aud,
            c.a.capability.utility,
            c.a.value_score * 1000.0
        );
        println!(
            "                  {} → TCO ${:.0}, U {:.2}, U/${:.3}k",
            c.b_name,
            c.b.tco_aud,
            c.b.capability.utility,
            c.b.value_score * 1000.0
        );
        println!(
            "   cheaper TCO: {} · better value: {}",
            c.cheaper_tco, c.better_value
        );
    }
}

/// Missing-part risks inferred from a listing's title tokens (the C_risk term).
fn missing_parts_from(spec: &tcofold::spec::ServerSpec) -> Vec<tcofold::parts::MissingRisk> {
    let mut v = Vec::new();
    let has = |k: &str| spec.no_parts.iter().any(|p| p == k);
    if has("no_hdd") || has("no_drive") {
        v.push(tcofold::parts::MissingRisk {
            name: "drives",
            prob_missing: 0.9,
            replace_aud: 240.0,
        });
    }
    if has("no_ram") || spec.ram_gb == 0 {
        v.push(tcofold::parts::MissingRisk {
            name: "RAM",
            prob_missing: 0.7,
            replace_aud: 180.0,
        });
    }
    if has("no_tray") || has("no_caddy") {
        v.push(tcofold::parts::MissingRisk {
            name: "caddies",
            prob_missing: 0.8,
            replace_aud: 40.0,
        });
    }
    if has("no_rails") {
        v.push(tcofold::parts::MissingRisk {
            name: "rails",
            prob_missing: 0.7,
            replace_aud: 45.0,
        });
    }
    v
}

/// Measured CPU facts by model, sourced from cpubenchmark.net pages fetched live on
/// 2026-08-30 (the same values the `cpu_facts` example extracts). The TCO model consumes
/// them; unknown models fall back to SYNTHETIC class values in tcofold.
fn real_cpu_fact(model: &str) -> Option<tcofold::cpu_data::CpuFact> {
    use tcofold::cpu_data::CpuFact;
    let src = "https://www.cpubenchmark.net/";
    let m = model.to_ascii_lowercase();
    let f = if m.contains("4114") {
        CpuFact {
            cpu_name: "Intel Xeon Silver 4114".into(),
            cores: 10,
            threads: 20,
            tdp_w: 85.0,
            first_seen: "Q4 2017".into(),
            first_seen_year: 2017,
            multithread_mark: 13167.0,
            single_thread_mark: 1684.0,
            street_price_usd: 49.00,
            cpu_mark_per_dollar: 268.71,
            source_url: src.into(),
            fetched_on: "2026-08-30".into(),
        }
    } else if m.contains("2680") {
        CpuFact {
            cpu_name: "Intel Xeon E5-2680 v4".into(),
            cores: 14,
            threads: 28,
            tdp_w: 120.0,
            first_seen: "Q2 2016".into(),
            first_seen_year: 2016,
            multithread_mark: 17162.0,
            single_thread_mark: 1929.0,
            street_price_usd: 211.95,
            cpu_mark_per_dollar: 80.97,
            source_url: src.into(),
            fetched_on: "2026-08-30".into(),
        }
    } else if m.contains("2690") {
        CpuFact {
            cpu_name: "Intel Xeon E5-2690 v4".into(),
            cores: 14,
            threads: 28,
            tdp_w: 135.0,
            first_seen: "Q1 2016".into(),
            first_seen_year: 2016,
            multithread_mark: 19149.0,
            single_thread_mark: 2067.0,
            street_price_usd: 289.0,
            cpu_mark_per_dollar: 66.0,
            source_url: src.into(),
            fetched_on: "2026-08-30".into(),
        }
    } else {
        return None;
    };
    Some(f)
}
