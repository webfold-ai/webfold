use crate::*;
use serde::Deserialize;
pub const ACT_URL: &str = "https://www.w3.org/WAI/content-assets/wcag-act-rules/testcases.json";
const BASE: &str = "https://www.w3.org/WAI/content-assets/wcag-act-rules/testcases/";
fn mapping() -> BTreeMap<&'static str, Vec<&'static str>> {
    BTreeMap::from([
        ("97a4e1", vec!["button-name"]),
        ("23a2a8", vec!["image-alt", "role-img-alt"]),
        ("c487ae", vec!["link-name", "area-alt"]),
        ("59796f", vec!["input-image-alt"]),
        ("b5c3f8", vec!["html-has-lang"]),
        ("bf051a", vec!["html-lang-valid"]),
        ("2779a5", vec!["document-title"]),
        ("674b10", vec!["aria-roles"]),
        ("5f99a7", vec!["aria-valid-attr"]),
        ("6a7281", vec!["aria-valid-attr-value"]),
        ("6cfa84", vec!["aria-hidden-focus"]),
        ("de46e4", vec!["valid-lang"]),
        ("4e8ab6", vec!["aria-required-attr"]),
        (
            "e086e5",
            vec![
                "label",
                "select-name",
                "aria-input-field-name",
                "aria-toggle-field-name",
            ],
        ),
        ("a25f45", vec!["td-headers-attr"]),
        ("akn7bn", vec!["frame-focusable-content"]),
        ("m6b1q3", vec!["aria-command-name"]),
        ("bc659a", vec!["meta-refresh"]),
        ("bisz58", vec!["meta-refresh-no-exceptions"]),
        ("b4f0c3", vec!["meta-viewport"]),
        ("8fc3b6", vec!["object-alt"]),
        ("b33eff", vec!["css-orientation-lock"]),
        ("7d6734", vec!["svg-img-alt"]),
        ("0ssw9k", vec!["scrollable-region-focusable"]),
        ("2t702h", vec!["summary-name"]),
        ("09o5cg", vec!["color-contrast-enhanced"]),
        ("afw4f7", vec!["color-contrast"]),
        ("73f2c2", vec!["autocomplete-valid"]),
        ("24afc2", vec!["avoid-inline-spacing"]),
        ("78fd32", vec!["avoid-inline-spacing"]),
        ("9e45ec", vec!["avoid-inline-spacing"]),
    ])
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    rule_id: String,
    testcase_id: String,
    url: String,
    expected: String,
    #[serde(default)]
    approved: bool,
}
#[derive(Deserialize)]
struct Manifest {
    count: usize,
    testcases: Vec<Case>,
}
fn manifest(data: &[u8], pin: &str) -> Result<Manifest> {
    if !is_hex(pin, 64) || sha(data) != pin {
        return Err("manifest digest mismatch".into());
    }
    let m: Manifest = serde_json::from_slice(data)?;
    if m.count != m.testcases.len() || m.count > 10000 {
        return Err("invalid manifest count".into());
    }
    let mut seen = BTreeSet::new();
    for c in &m.testcases {
        let url = url::Url::parse(&c.url)?;
        if c.rule_id.len() != 6
            || !c
                .rule_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            || !(40..=64).contains(&c.testcase_id.len())
            || !is_hex(&c.testcase_id, c.testcase_id.len())
            || !seen.insert((&c.rule_id, &c.testcase_id))
            || !["passed", "failed", "inapplicable"].contains(&c.expected.as_str())
            || url.scheme() != "https"
            || url.host_str() != Some("www.w3.org")
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || !url.as_str().starts_with(&format!("{BASE}{}/", c.rule_id))
        {
            return Err("invalid fixture identity".into());
        }
    }
    Ok(m)
}
fn verdict(v: &Value, ids: &[&str]) -> String {
    let Ok(states) = rules(v) else {
        return "not_measured".into();
    };
    let Some(found) = ids
        .iter()
        .map(|id| states.get(*id).map(String::as_str))
        .collect::<Option<Vec<_>>>()
    else {
        return "not_measured".into();
    };
    for st in ["failed", "incomplete", "passed", "inapplicable"] {
        if found.contains(&st) {
            return st.into();
        }
    }
    "not_measured".into()
}
fn select<'a>(rows: &'a [Case], map: &BTreeMap<&str, Vec<&str>>, limit: usize) -> Vec<&'a Case> {
    let mut groups: BTreeMap<_, Vec<&Case>> = BTreeMap::new();
    for c in rows {
        if c.approved && map.contains_key(c.rule_id.as_str()) {
            groups.entry((&c.rule_id, &c.expected)).or_default().push(c);
        }
    }
    for g in groups.values_mut() {
        g.sort_by(|a, b| b.testcase_id.cmp(&a.testcase_id));
    }
    let mut out = vec![];
    while out.len() < limit {
        let before = out.len();
        for g in groups.values_mut() {
            if out.len() < limit {
                if let Some(c) = g.pop() {
                    out.push(c)
                }
            }
        }
        if out.len() == before {
            break;
        }
    }
    out
}
pub fn act(path: &Path, pin: &str, limit: usize, bin: Option<&Path>) -> Result<Value> {
    if !(1..=500).contains(&limit) {
        return Err("limit must be 1..500".into());
    }
    let m = manifest(&read(path)?, pin)?;
    let map = mapping();
    let catalogue = catalogue()?;
    if map.values().flatten().any(|id| !catalogue.contains(*id)) {
        return Err("candidate map contains unknown native rule".into());
    }
    // Count approved rules and examples independently from benchmark decisions.
    // A mapped rule is only a candidate correspondence, not a conformance claim.
    let mut approved_rule_cases = BTreeMap::<&str, usize>::new();
    let mut unmapped_approved_rules = BTreeMap::<&str, usize>::new();
    for c in m.testcases.iter().filter(|c| c.approved) {
        *approved_rule_cases.entry(c.rule_id.as_str()).or_default() += 1;
        if !map.contains_key(c.rule_id.as_str()) {
            *unmapped_approved_rules
                .entry(c.rule_id.as_str())
                .or_default() += 1;
        }
    }
    let selected = select(&m.testcases, &map, limit);
    let mut selected_expected = BTreeMap::<&str, usize>::new();
    let mut results = vec![];
    let mut counts = BTreeMap::<String, usize>::new();
    let mut matches = 0;
    let mut decisions = 0;
    let fingerprint = bin.map(binary_hash).transpose()?;
    for c in selected {
        *selected_expected.entry(c.expected.as_str()).or_default() += 1;
        let start = Instant::now();
        let began = Utc::now();
        let actual = if let Some(bin) = bin {
            match run(
                bin,
                &[
                    "lighthouse",
                    &c.url,
                    "--form-factor",
                    "desktop",
                    "--only-categories",
                    "accessibility",
                    "--output",
                    "json",
                    "--quiet",
                ],
                Duration::from_secs(90),
            ) {
                Ok(raw) => match serde_json::from_slice::<Value>(&raw) {
                    Ok(v)
                        if v["requestedUrl"] == c.url
                            && v["finalDisplayedUrl"] == c.url
                            && v["configSettings"]["formFactor"] == "desktop"
                            && v["fetchTime"]
                                .as_str()
                                .and_then(|s| date(s).ok())
                                .is_some_and(|t| {
                                    t >= began - chrono::Duration::seconds(5)
                                        && t <= Utc::now() + chrono::Duration::seconds(5)
                                }) =>
                    {
                        verdict(&v, &map[c.rule_id.as_str()])
                    }
                    _ => "error".into(),
                },
                Err(e) if e.to_string() == "timeout" => "timeout".into(),
                Err(_) => "error".into(),
            }
        } else {
            "not_measured".into()
        };
        *counts.entry(actual.clone()).or_default() += 1;
        if ["passed", "failed", "inapplicable"].contains(&actual.as_str()) {
            decisions += 1;
        }
        if actual == c.expected {
            matches += 1;
        }
        results.push(json!({"rule_id":c.rule_id,"case_id":c.testcase_id,"url":c.url,"expected":c.expected,"actual":actual,"elapsed_ms":start.elapsed().as_millis() as u64}));
    }
    if let (Some(b), Some(h)) = (bin, &fingerprint) {
        if binary_hash(b)? != *h {
            return Err("binary changed".into());
        }
    }
    let total = results.len();
    Ok(
        json!({"source":ACT_URL,"manifest_sha256":pin,"manifest_cases":m.count,"manifest_rules":m.testcases.iter().map(|c|&c.rule_id).collect::<BTreeSet<_>>().len(),"approved_cases":m.testcases.iter().filter(|c|c.approved).count(),"mapped_approved_cases":m.testcases.iter().filter(|c|c.approved&&map.contains_key(c.rule_id.as_str())).count(),"candidate_mapping":map,"approved_rule_count":approved_rule_cases.len(),"mapped_approved_rule_count":approved_rule_cases.len()-unmapped_approved_rules.len(),"unmapped_approved_cases":unmapped_approved_rules.values().sum::<usize>(),"unmapped_approved_rules":unmapped_approved_rules,"selected_expected":selected_expected,"selected":total,"decided":decisions,"matched":matches,"disagreed":decisions-matches,"outcomes":counts,"agreement_among_decided":(decisions>0).then(||matches as f64/decisions as f64),"agreement_all_selected":(decisions>0 && total>0).then(||matches as f64/total as f64),"mode":if bin.is_some(){"native"}else{"inventory_only"},"native_binary_sha256":fingerprint,"form_factor":"desktop","results":results}),
    )
}
#[derive(Deserialize, Clone)]
struct Fixture {
    id: String,
    code: String,
    expected: bool,
    body: String,
}
fn fixtures() -> Result<Vec<Fixture>> {
    Ok(serde_json::from_str(include_str!(
        "../../../bench/accessibility-monitor/htmlcs-fixtures.json"
    ))?)
}
use std::{
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
struct Server {
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Server {
    fn start(cases: Vec<Fixture>) -> Result<Self> {
        let l = TcpListener::bind("127.0.0.1:0")?;
        let addr = l.local_addr()?;
        l.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let _ = serve(s, &cases);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
fn serve(mut s: TcpStream, cases: &[Fixture]) -> std::io::Result<()> {
    use std::io::{BufRead, BufReader};
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    s.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new((&mut s).take(8192)).read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let found = if words.next() == Some("GET") {
        words
            .next()
            .and_then(|p| p.strip_prefix('/'))
            .and_then(|p| cases.iter().find(|c| c.id == p))
    } else {
        None
    };
    let (status,body)=match found{Some(c)=>("200 OK",format!("<!doctype html><html lang=\"en\"><head><title>Accessibility technique fixture</title></head><body><main><h1>Fixture</h1>{}</main></body></html>",c.body)),None=>("404 Not Found",String::new())};
    write!(s,"HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
}
pub fn htmlcs(reference: &Path, bin: Option<&Path>) -> Result<Value> {
    let raw = read(reference)?;
    let doc: Value = serde_json::from_slice(&raw)?;
    let cases = fixtures()?;
    let refs = doc["results"]
        .as_array()
        .ok_or("missing reference results")?;
    if refs.len() != cases.len() {
        return Err("reference fixture count mismatch".into());
    }
    let srv = Server::start(cases.clone())?;
    let mut results = vec![];
    let fingerprint = bin.map(binary_hash).transpose()?;
    for c in cases {
        let mut matched = refs.iter().filter(|r| r["id"] == c.id);
        let r = matched.next().ok_or("missing reference fixture")?;
        if matched.next().is_some()
            || r["expected"] != c.expected
            || r["technique"] != c.code
            || r["stable"].as_bool().is_none()
        {
            return Err("invalid reference fixture".into());
        }
        let reference = if r["stable"] == true {
            Some(r["observed"].as_bool().ok_or("invalid observation")?)
        } else {
            None
        };
        let url = format!("http://{}/{}", srv.addr, c.id);
        let began = Instant::now();
        let native = bin
            .and_then(|b| run(b, &[&url, "--desktop"], Duration::from_secs(90)).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| {
                if v["url"] != url
                    || v["technique_state"] != "observed"
                    || !v["technique_catalogue"]
                        .as_array()?
                        .iter()
                        .any(|x| x == &c.code)
                {
                    return None;
                }
                Some(
                    v["technique_observations"]
                        .as_array()?
                        .iter()
                        .any(|x| x["id"] == c.code),
                )
            });
        results.push(json!({"id":c.id,"expected":c.expected,"reference":reference,"native":native,"native_state":if native.is_some(){"measured"}else if bin.is_some(){"error"}else{"not_measured"},"native_cold_wall_ms":bin.map(|_|began.elapsed().as_millis() as u64)}));
    }
    if let (Some(b), Some(h)) = (bin, &fingerprint) {
        if binary_hash(b)? != *h {
            return Err("binary changed".into());
        }
    }
    Ok(
        json!({"fixtures":results.len(),"reference_sha256":sha(&raw),"native_binary_sha256":fingerprint,"reference_matched":results.iter().filter(|r|r["reference"]==r["expected"]).count(),"native_measured":results.iter().filter(|r|r["native_state"]=="measured").count(),"native_matched":results.iter().filter(|r|r["native"]==r["expected"]).count(),"results":results,"timing_notice":"Reference in-page audit times and native cold-process times are not equivalent; no speedup inferred."}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_is_pinned_and_rejects_unsafe_or_duplicate_fixtures() {
        let case = json!({"ruleId":"97a4e1","testcaseId":"a".repeat(40),"expected":"passed",
            "url":format!("{BASE}97a4e1/{}.html","a".repeat(40)),"approved":true});
        let mut m = json!({"count":1,"testcases":[case.clone()]});
        let data = encode(&m).unwrap();
        assert!(manifest(&data, &sha(&data)).is_ok());
        assert!(manifest(&data, &"b".repeat(64)).is_err());
        m["testcases"][0]["url"] = json!("https://www.w3.org.evil.example/97a4e1/test.html");
        let data = encode(&m).unwrap();
        assert!(manifest(&data, &sha(&data)).is_err());
        m = json!({"count":2,"testcases":[case.clone(),case]});
        let data = encode(&m).unwrap();
        assert!(manifest(&data, &sha(&data)).is_err());
    }
    #[test]
    fn inventory_only_has_no_agreement_score() {
        let case = json!({"ruleId":"97a4e1","testcaseId":"a".repeat(40),"expected":"passed",
            "url":format!("{BASE}97a4e1/{}.html","a".repeat(40)),"approved":true});
        let unmapped = json!({"ruleId":"0va7u6","testcaseId":"b".repeat(40),"expected":"failed",
            "url":format!("{BASE}0va7u6/{}.html","b".repeat(40)),"approved":true});
        let data = encode(&json!({"count":2,"testcases":[case,unmapped]})).unwrap();
        let dir = std::env::temp_dir().join(format!("a11y-act-test-{}", id().unwrap()));
        private_dir(&dir).unwrap();
        let path = dir.join("manifest.json");
        write_new(&path, &data).unwrap();
        let result = act(&path, &sha(&data), 1, None);
        std::fs::remove_dir_all(dir).unwrap();
        let result = result.unwrap();
        assert_eq!(result["selected"], 1);
        assert_eq!(result["approved_rule_count"], 2);
        assert_eq!(result["mapped_approved_rule_count"], 1);
        assert_eq!(result["unmapped_approved_cases"], 1);
        assert_eq!(result["unmapped_approved_rules"]["0va7u6"], 1);
        assert_eq!(result["selected_expected"]["passed"], 1);
        assert_eq!(result["decided"], 0);
        assert_eq!(result["outcomes"]["not_measured"], 1);
        assert!(result["agreement_among_decided"].is_null());
        assert!(result["agreement_all_selected"].is_null());
    }
    #[test]
    fn map_in_catalogue() {
        let ids = catalogue().unwrap();
        assert_eq!(mapping().len(), 31);
        assert!(mapping().values().flatten().all(|id| ids.contains(*id)));
    }
    #[test]
    fn verdict_fail_incomplete() {
        let mut v = synthetic_report("webfold.ai", "desktop");
        assert_eq!(verdict(&v, &["button-name"]), "passed");
        for r in v["webfoldAccessibility"]["rules"].as_array_mut().unwrap() {
            if r["id"] == "button-name" {
                r["state"] = json!("incomplete");
            }
        }
        assert_eq!(verdict(&v, &["button-name"]), "incomplete");
        assert_eq!(verdict(&v, &["made-up"]), "not_measured");
    }
    #[test]
    fn selection_stratified() {
        let make = |id: &str, expected: &str| Case {
            rule_id: "97a4e1".into(),
            testcase_id: id.into(),
            url: "".into(),
            expected: expected.into(),
            approved: true,
        };
        let rows = vec![
            make("a", "failed"),
            make("b", "failed"),
            make("c", "passed"),
        ];
        let chosen = select(&rows, &mapping(), 2);
        assert_ne!(chosen[0].expected, chosen[1].expected);
    }
}
