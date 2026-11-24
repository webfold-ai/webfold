"use strict";
/* Vanilla JS. Data is fetched as JSON from ./data (serve with `python3 -m http.server` in this folder). */
const $ = (s, r = document) => r.querySelector(s);
const el = (tag, attrs = {}, ...kids) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") e.className = v; else if (k === "html") e.innerHTML = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v); else if (v !== null && v !== undefined && v !== false) e.setAttribute(k, v === true ? "" : v);
  }
  for (const k of kids.flat()) if (k !== null && k !== undefined) e.append(k.nodeType ? k : document.createTextNode(k));
  return e;
};
const esc = s => String(s ?? "").replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const fmtB = n => n == null ? "" : n < 1024 ? n + " B" : n < 1048576 ? (n / 1024).toFixed(1) + " KB" : (n / 1048576).toFixed(1) + " MB";
const short = (s, n = 90) => s && s.length > n ? s.slice(0, n - 1) + "…" : s || "";
const get = p => fetch("data/" + p).then(r => { if (!r.ok) throw new Error(p + " " + r.status); return r.json(); });
const S = { manifest: null, log: null, tasks: null, changes: null, history: null, docs: {}, doc: null, sel: null };

async function main() {
  try {
    [S.manifest, S.log, S.tasks, S.changes, S.history] = await Promise.all(["manifest.json", "log.json", "tasks.json", "changes.json", "history.json"].map(get));
  } catch (e) {
    document.querySelector("main").prepend(el("p", { class: "note" }, "Could not load data: " + e.message + ". Serve this folder over HTTP (python3 -m http.server) rather than opening the file directly."));
    return;
  }
  const m = S.manifest;
  $("#chips").append(
    el("span", { class: "chip", html: `webfold <b>${esc(m.build.webfold_version)}</b> @ <b>${esc(m.build.webfold_git_head.slice(0, 7))}</b>` }),
    el("span", { class: "chip", html: `superdocuments <b>${esc(m.build.superdocuments.slice(0, 7))}</b>` }),
    el("span", { class: "chip", html: `${m.documents.filter(d => d.source_id !== "gallery:generated").length} public documents + ${m.documents.filter(d => d.source_id === "gallery:generated").length} synthetic gallery files` }),
    el("span", { class: "chip", html: `inventory <b>${m.inventory.found}/${m.inventory.expected}</b> titles` }),
    el("span", { class: "chip", html: `${m.counts.requests} logged requests` }));
  $("#attrib").textContent = m.attribution;
  $("#tabs").addEventListener("click", e => { const b = e.target.closest("button"); if (b) show(b.dataset.view); });
  $("#ev-close").onclick = () => $("#evidence").hidden = true;
  viewA(); viewB(); viewC(); viewD(); viewH(); viewS();
  const h = location.hash.replace("#", ""); if (h) show(h[0]);
}
function show(v) {
  document.querySelectorAll("#tabs button").forEach(b => b.setAttribute("aria-selected", b.dataset.view === v));
  document.querySelectorAll(".view").forEach(s => s.hidden = s.id !== "view-" + v);
  history.replaceState(null, "", "#" + v);
}

/* ---------- View A: acquisition replay ---------- */
function viewA() {
  const root = $("#view-a"), L = S.log, m = S.manifest;
  const events = L.events;
  root.append(el("h2", {}, "A · Acquisition log replay"),
    el("p", { class: "sub", html: `Replays the ${m.counts.requests} requests recorded in <code>acquisition-log.jsonl</code> (plus pagination summaries and the ${events.filter(e => e.kind === "proc").length} processing results; ${events.length} events) exactly as recorded (discovery, pagination, robots probes, document downloads, retries, the second monitoring pass), followed by the processing stage from <code>process-results.json</code>. The clock shows recorded UTC times; only the playback speed is changed. Nothing here is generated for display.` }));
  const k = {};
  const kp = (id, label) => { k[id] = el("div", { class: "n" }, "0"); return el("div", { class: "kpi" }, k[id], el("div", { class: "l" }, label)); };
  const bar = el("i"); const barBox = el("div", { class: "bar" }, bar);
  const found = kp("found", `titles found (expected ${m.inventory.expected})`);
  found.append(barBox);
  root.append(el("div", { class: "kpis" }, found, kp("pages", "API pages walked"), kp("docs", `unique documents downloaded (of ${m.counts.downloads_expected}; repeat downloads stay in the log)`), kp("bytes", "bytes received"), kp("fail", "failed or refused requests"), kp("retry", "retries"), kp("routes", "documents parsed")));
  const clock = el("span", { class: "clock" }, "—");
  const speed = el("select", {}, ...[["1×", 1], ["10×", 10], ["60×", 60], ["300×", 300], ["Instant", 1e9]].map(([l, v], i) => el("option", { value: v, selected: v === 60 }, l)));
  const scrub = el("input", { type: "range", min: 0, max: events.length, value: 0, "aria-label": "Replay position", style: "flex:1;min-width:160px" });
  const play = el("button", { class: "btn" }, "Play");
  const filt = el("select", {}, ...["all stages", "robots", "permission", "discovery", "metadata", "download", "abs", "monitor", "processing"].map(v => el("option", { value: v }, v)));
  root.append(el("div", { class: "controls" }, play, el("label", { class: "small" }, "speed ", speed), scrub, clock, el("label", { class: "small" }, "filter ", filt)));
  const tbody = el("tbody"); const box = el("div", { class: "logbox" }, el("table", { class: "log" }, el("thead", {}, el("tr", {}, ...["time (UTC)", "stage", "request / event", "status", "size", "ms", "note"].map(h => el("th", {}, h)))), tbody));
  root.append(box);
  const routes = el("div", { class: "card", style: "margin-top:12px" });
  root.append(routes);
  let pos = 0, timer = null, vtime = null;
  const row = ev => {
    const cls = ev.kind === "summary" ? "sum" : ev.kind === "proc" ? "proc" : (ev.status === null || ev.status >= 400) ? "fail" : ev.retry ? "retry" : "";
    const st = ev.kind === "proc" ? el("span", { class: "tag " + (ev.route || "").split(":")[0] }, ev.route) : ev.status === undefined ? "" : el("span", { class: ev.status === null ? "snull" : "s" + String(ev.status)[0] + "xx" }, ev.status === null ? "no response" : ev.status);
    return el("tr", { class: cls, "data-stage": ev.stage_group }, el("td", {}, (ev.ts || "").replace("T", " ").replace("Z", "").slice(5, 23)), el("td", {}, ev.stage), el("td", { title: ev.url || ev.label }, short(ev.label, 110)), el("td", {}, st), el("td", {}, ev.bytes != null ? fmtB(ev.bytes) : ""), el("td", {}, ev.ms != null ? ev.ms : ""), el("td", { title: ev.note }, short(ev.note, 70)));
  };
  const seen = new Set();
  const stat = { found: 0, pages: 0, docs: 0, bytes: 0, fail: 0, retry: 0, routes: {} };
  const apply = ev => {
    if (ev.kind === "summary") { stat.found = ev.found_so_far; stat.pages++; }
    else if (ev.kind === "proc") { stat.routes[ev.route] = (stat.routes[ev.route] || 0) + 1; }
    else {
      stat.bytes += ev.bytes || 0;
      if (ev.status === null || ev.status >= 400) stat.fail++;
      if (ev.retry) stat.retry++;
      if (ev.stage_group === "download" && ev.status === 200 && !seen.has(ev.url)) { seen.add(ev.url); stat.docs++; }
    }
  };
  const paint = () => {
    k.found.textContent = stat.found; k.pages.textContent = stat.pages; k.docs.textContent = stat.docs; k.bytes.textContent = fmtB(stat.bytes); k.fail.textContent = stat.fail; k.retry.textContent = stat.retry;
    k.routes.textContent = Object.values(stat.routes).reduce((a, b) => a + b, 0);
    bar.style.width = Math.min(100, 100 * stat.found / m.inventory.expected) + "%";
    routes.innerHTML = "<strong>Parser routes so far</strong> &nbsp;" + Object.entries(stat.routes).map(([r, n]) => `<span class="tag ${r.split(":")[0]}">${esc(r)}</span> ${n}`).join(" &nbsp; ") + (Object.keys(stat.routes).length ? "" : "<span class='small'>(processing stage not reached yet)</span>");
  };
  const step = n => {
    const target = Math.min(events.length, n);
    for (; pos < target; pos++) { const ev = events[pos]; apply(ev); const tr = row(ev); if (filt.value === "all stages" || ev.stage_group === filt.value) tbody.append(tr); vtime = ev.ts; }
    clock.textContent = vtime ? vtime.replace("T", " ").replace("Z", " UTC") + `  (${pos}/${events.length})` : "—";
    scrub.value = pos; paint(); box.scrollTop = box.scrollHeight;
  };
  const reset = () => { pos = 0; seen.clear(); tbody.innerHTML = ""; Object.assign(stat, { found: 0, pages: 0, docs: 0, bytes: 0, fail: 0, retry: 0, routes: {} }); vtime = null; };
  const tick = () => {
    const sp = +speed.value;
    if (sp >= 1e9) { step(events.length); stop(); return; }
    // advance by recorded time: next event is due after (t_next - t_now)/speed (cap 0.6 s so long gaps stay watchable)
    const nxt = events[pos]; if (!nxt) { stop(); return; }
    const gap = pos ? Math.max(0, (nxt.t - events[pos - 1].t)) : 0;
    step(pos + 1);
    timer = setTimeout(tick, Math.min(600, Math.max(8, 1000 * gap / sp)));
  };
  const stop = () => { clearTimeout(timer); timer = null; play.textContent = pos >= events.length ? "Replay again" : "Play"; };
  play.onclick = () => { if (timer) { stop(); return; } if (pos >= events.length) reset(); play.textContent = "Pause"; tick(); };
  scrub.oninput = () => { stop(); const target = +scrub.value; reset(); step(target); };
  filt.onchange = () => { stop(); const p = pos; reset(); step(p); };
  step(0); paint();
  const fx = m.fixture;
  if (fx) {
    const t = el("table", { class: "t" }, el("thead", {}, el("tr", {}, ...["driver (W1: list every record by paging)", "records found / expected", "duplicates emitted", "requests", "seconds", "server rejection reasons (counts)"].map(h => el("th", {}, h)))), el("tbody", {}, ...fx.rows.map(r => el("tr", {}, el("td", {}, r.driver), el("td", {}, `${r.found} / ${r.expected} (${r.found_pct}%)`), el("td", {}, r.duplicates), el("td", {}, r.requests ?? "n/a"), el("td", {}, r.secs), el("td", { class: "small" }, Object.entries(r.reasons).map(([k, v]) => k + " " + v).join(", "))))));
    root.append(el("div", { class: "card", style: "margin-top:14px" }, el("h3", { style: "margin-top:0" }, "Stateful portal: FIXTURE, not a live source"), el("p", { class: "small", html: esc(fx.note) }), el("div", { style: "overflow:auto" }, t)));
  }
  root.append(el("p", { class: "small", html: "Processing-stage rows are ordered by completion (four workers ran concurrently); their start/finish times are recorded in <code>process-results.json</code>. Rows with a red background are real 4xx/5xx/no-response results, kept in the log." }));
}

/* ---------- View B: inspect ---------- */
function viewB() {
  const root = $("#view-b"), m = S.manifest;
  root.append(el("h2", {}, "B · Inspect a document: original | structured extraction | Markdown"),
    el("p", { class: "sub", html: "Pick a document and click any block (or spreadsheet cell). Each block shows its route and warnings; <b>Inspect evidence</b> opens URL, acquisition time, SHA-256, parser revision and licence. The structured JSON is <b>derived by <code>structure.py</code> from the Markdown that the webfold binary produced</b> (it is not emitted by superdocuments), and the Markdown pane is rendered back from that JSON (round trip checked)." }));
  const sel = el("select", { id: "doc-pick", "aria-label": "Document" });
  const groups = {};
  for (const id of m.showcase) { const d = m.documents.find(x => x.id === id); (groups[d.group] = groups[d.group] || []).push(d); }
  for (const [g, ds] of Object.entries(groups)) { const og = el("optgroup", { label: g }); ds.forEach(d => og.append(el("option", { value: d.id }, d.label))); sel.append(og); }
  const info = el("div", { class: "small", id: "doc-info", style: "margin:6px 0 10px" });
  root.append(el("div", { class: "controls" }, el("label", {}, "Document ", sel)), info, $("#evidence"), el("div", { class: "split", id: "split" }));
  sel.onchange = () => loadDoc(sel.value);
  loadDoc(m.showcase[0]);
}
async function loadDoc(id, focusBlock) {
  const pick = $("#doc-pick"); if (pick) pick.value = id;
  if (!S.docs[id]) S.docs[id] = await get("bench/docs/" + id + ".json");
  const d = S.docs[id]; S.doc = d;
  const dm = S.manifest.documents.find(x => x.id === id);
  $("#doc-info").innerHTML = `route <span class="tag ${d.header.route.split(":")[0]}">${esc(d.header.route)}</span> &nbsp; ${d.blocks.length} blocks &nbsp; Markdown round trip identical: <b>${d.header.roundtrip_md_identical === null ? "n/a (cell grid read from the XLSX)" : d.header.roundtrip_md_identical}</b> &nbsp; ${dm.warnings.length ? `<span style="color:var(--warn)">${dm.warnings.length} document-level warning(s): ${esc(dm.warnings.join("; "))}</span>` : ""}` + (d.note ? `<div class="note">${esc(d.note)}</div>` : "");
  const split = $("#split"); split.innerHTML = "";
  const orig = el("div", { class: "body", id: "orig" }), ext = el("div", { class: "body", id: "ext" }), md = el("div", { class: "body", id: "mdp" });
  split.append(el("div", { class: "pane" }, el("h4", {}, "Original"), orig), el("div", { class: "pane" }, el("h4", {}, "Structured extraction"), ext), el("div", { class: "pane" }, el("h4", {}, "Markdown (rendered from the JSON)"), md));
  const LIMIT = 700;
  const frag = document.createDocumentFragment();
  d.blocks.slice(0, LIMIT).forEach(b => frag.append(blockEl(d, b)));
  ext.append(frag);
  if (d.blocks.length > LIMIT) ext.append(el("button", { class: "btn alt", onclick: e => { const f = document.createDocumentFragment(); d.blocks.slice(LIMIT).forEach(b => f.append(blockEl(d, b))); e.target.replaceWith(f); } }, `Show remaining ${d.blocks.length - LIMIT} blocks`));
  const lines = (d.md || "").split("\n");
  const pre = el("pre", { class: "md" }); lines.forEach((ln, i) => pre.append(el("span", { class: "ln", id: "ln" + (i + 1) }, ln || " ")));
  md.append(pre);
  renderOriginal(d, null);
  const first = focusBlock || (d.blocks.find(b => /^\(1\)/.test(b.text || "") && b.md_lines && b.md_lines[0] > 60) || d.blocks.find(b => b.kind !== "heading" && (b.text || "").length > 40) || d.blocks[0]).id;
  selectBlock(first);
}
function blockEl(d, b) {
  const meta = [b.kind + (b.level ? b.level : ""), b.page ? "p." + b.page + (b.page_basis === "inherited" ? "~" : "") : null, b.sheet && b.kind === "table" ? "sheet " + b.sheet + " " + b.range : null, b.md_lines ? "md L" + b.md_lines[0] + (b.md_lines[1] !== b.md_lines[0] ? "–" + b.md_lines[1] : "") : null, "route " + b.route].filter(Boolean).join(" · ");
  const e = el("div", { class: "blk " + (b.kind === "heading" ? "h" + Math.min(b.level || 2, 6) : ""), "data-id": b.id, onclick: () => selectBlock(b.id) });
  if (b.kind === "table") {
    if (b.cells && b.cells[0] && b.cells[0].a1) {
      const rows = {};
      b.cells.slice(0, 1400).forEach(c => (rows[c.row] = rows[c.row] || []).push(c));
      const t = el("table", {}, el("tbody", {}, ...Object.keys(rows).slice(0, 60).map(r => el("tr", {}, ...rows[r].slice(0, 14).map(c => el("td", { class: "cell" + (c.warnings.length ? " warn" : ""), "data-a1": c.a1, title: c.a1 + (c.warnings.length ? ": " + c.warnings.join("; ") : ""), onclick: ev => { ev.stopPropagation(); selectCell(b.id, c.a1); } }, short(c.display, 22)))))));
      e.append(el("div", { class: "meta" }, meta), t, el("div", { class: "small" }, "first 60 rows × 14 columns shown; the JSON holds all " + b.n_cells + " cells"));
    } else {
      const rows = {}; (b.cells || []).forEach(c => (rows[c.row] = rows[c.row] || []).push(c));
      e.append(el("div", { class: "meta" }, meta), el("table", {}, el("tbody", {}, ...Object.keys(rows).slice(0, 40).map(r => el("tr", {}, ...rows[r].map(c => el(c.header ? "th" : "td", { title: "row " + c.row + ", col " + c.col }, short(c.text, 40))))))));
    }
  } else {
    e.append(el("div", { html: esc(short(b.text, 600)) }), el("div", { class: "meta" }, meta));
  }
  if (b.warnings && b.warnings.length) e.append(el("div", { class: "meta w" }, "warning: " + b.warnings.join("; ")));
  return e;
}
function selectBlock(id) {
  const d = S.doc, b = d.blocks.find(x => x.id === id); if (!b) return; S.sel = { id };
  document.querySelectorAll("#ext .blk.sel").forEach(x => x.classList.remove("sel"));
  let node = $(`#ext .blk[data-id="${id}"]`);
  if (!node) { return; }
  node.classList.add("sel"); node.scrollIntoView({ block: "nearest" });
  document.querySelectorAll("#mdp .ln.sel").forEach(x => x.classList.remove("sel"));
  if (b.md_lines) { for (let i = b.md_lines[0]; i <= b.md_lines[1]; i++) { const n = $("#ln" + i); if (n) n.classList.add("sel"); } const f = $("#ln" + b.md_lines[0]); if (f) f.scrollIntoView({ block: "center" }); }
  renderOriginal(d, b);
  showEvidence(d, b);
}
function selectCell(bid, a1) {
  const d = S.doc, b = d.blocks.find(x => x.id === bid);
  selectBlock(bid);
  document.querySelectorAll("#ext td.cell.sel").forEach(x => x.classList.remove("sel"));
  const t = $(`#ext td.cell[data-a1="${a1}"]`); if (t) t.classList.add("sel");
  const c = b.cells.find(x => x.a1 === a1);
  renderOriginal(d, b, c); showEvidence(d, b, c);
}
function renderOriginal(d, b, cell) {
  const o = $("#orig"); o.innerHTML = "";
  const og = d.original;
  if (!og) { o.append(el("p", { class: "small" }, "No visual original is bundled for this document.")); return; }
  if (og.type === "pdf-pages") {
    const pg = (b && b.page) || 1; const f = og.pages[String(pg)] || og.pages[Object.keys(og.pages)[0]];
    o.append(el("div", { class: "small" }, og.label + (b && b.page ? ` · page ${pg}` : "")), f ? el("img", { src: "data/" + f, alt: "Page " + pg + " of the original PDF", loading: "lazy" }) : el("p", { class: "small" }, "page image not bundled for page " + pg));
    if (og.note) o.append(el("p", { class: "small" }, og.note));
  } else if (og.type === "xlsx-grid") {
    o.append(el("div", { class: "small" }, "Source cells read from the XLSX XML (value, number format) next to the selected cell. This is the source, not webfold's output."));
    const blk = b && b.kind === "table" ? b : d.blocks.find(x => x.kind === "table" && x.sheet === "Data1") || d.blocks.find(x => x.kind === "table");
    const c = cell || (blk.cells.find(x => x.a1 === "B40")) || blk.cells[0];
    const near = blk.cells.filter(x => Math.abs(x.row - c.row) <= 3 && Math.abs(x.col - c.col) <= 2);
    o.append(el("table", { class: "t" }, el("thead", {}, el("tr", {}, ...["cell", "raw value (XML)", "number format", "displayed"].map(h => el("th", {}, h)))), el("tbody", {}, ...near.map(x => el("tr", { style: x.a1 === c.a1 ? "background:var(--hl)" : "" }, el("td", {}, blk.sheet + "!" + x.a1), el("td", {}, String(x.value)), el("td", {}, x.number_format), el("td", {}, x.display))))));
  } else if (og.type === "text") {
    o.append(el("div", { class: "small" }, og.label), el("pre", { class: "md" }, og.text));
  }
}
function showEvidence(d, b, cell) {
  const meta = d.meta || {}, h = d.header;
  const rows = [["document", d.id], ["source URL", meta.source_url], ["acquired (UTC)", meta.acquired_at], ["HTTP status", meta.http_status], ["source SHA-256", h.source_sha256], ["markdown SHA-256", h.md_sha256],
    ["route", b ? b.route : h.route], ["parser / tool (this view)", h.parser || "unknown"], ["baseline route (webfold 0.1.0 release)", h.route_baseline || "unknown"],
    ["structure script", "structure.py sha256 " + h.script_sha256.slice(0, 16)], ["location", [b && b.page ? "page " + b.page + (b.page_basis ? " (" + b.page_basis + ")" : "") : null, cell ? d.blocks.find(x => x.id === b.id).sheet + "!" + cell.a1 : (b && b.sheet ? "sheet " + b.sheet : null), b && b.md_lines ? "Markdown lines " + b.md_lines.join("–") : null, b && b.section_path && b.section_path.length ? "section " + b.section_path.join(" › ") : null].filter(Boolean).join("; ") || "unknown"],
    ["version", meta.version_start ? "compilation start " + meta.version_start + (meta.compilation_number ? ", compilation " + meta.compilation_number : "") + (meta.register_id ? ", registerId " + meta.register_id : "") : "unknown"],
    ["effective date", meta.effective_date || "unknown"], ["licence", meta.licence], ["attribution", meta.attribution], ["warnings", ((cell ? cell.warnings : (b && b.warnings)) || []).join("; ") || "none recorded"]];
  const body = $("#ev-body"); body.innerHTML = "";
  body.append(el("dl", { class: "ev" }, ...rows.flatMap(([k, v]) => [el("dt", {}, k), el("dd", {}, v == null ? "unknown" : String(v))])));
  $("#evidence").hidden = false;
}

/* ---------- View C: tasks ---------- */
function viewC() {
  const root = $("#view-c");
  root.append(el("h2", {}, "C · Checkable tasks"), el("p", { class: "sub", html: "Tasks 1, 2, 3, 4 and 6 were checked by hand against the original (a rendered PDF page or image, or the spreadsheet's own XML opened in a spreadsheet application), <em>not</em> against pipeline output; task 5 was re-queried at the source API, not looked at. Each verification record says exactly what was compared. Use the links to open the same block in view B." }));
  S.tasks.forEach((t, i) => {
    const c = el("div", { class: "card task", id: "task-" + t.id });
    c.append(el("h3", {}, `${i + 1}. ${t.title}`), el("div", { class: "q" }, t.question), el("div", { class: "ans", html: "<b>Answer:</b> " + esc(t.answer) }));
    if (t.answer_note) c.append(el("p", { class: "small" }, t.answer_note));
    c.append(el("div", { class: "ver", html: `<b>Hand verification:</b> ${esc(t.verification.status)}; ${esc(t.verification.method)} <i>(${esc(t.verification.when)})</i>` }));
    const ol = el("ol", { class: "trail" });
    t.trail.forEach(s => ol.append(el("li", {}, s.text + " ", s.doc ? el("button", { class: "link", onclick: () => { show("b"); loadDoc(s.doc, s.block); } }, "open in B") : null)));
    c.append(el("div", { class: "small", style: "margin-top:8px" }, "Evidence trail"), ol);
    root.append(c);
  });
}

/* ---------- View D: change monitoring ---------- */
function viewD() {
  const root = $("#view-d"), C = S.changes;
  root.append(el("h2", {}, "D · Change monitoring: a controlled source update"), el("p", { class: "sub", html: C.intro }));
  const p = C.monitor_pass;
  root.append(el("div", { class: "kpis" }, ...[[p.requests, "API requests in the no-change monitoring pass"], [p.unchanged + " / " + p.documents_after, "documents unchanged (skipped, 0 downloads)"], [p.new.length + p.changed.length + p.withdrawn.length, "new, changed or withdrawn"], [p.span_s + " s", "wall time of the pass"]].map(([n, l]) => el("div", { class: "kpi" }, el("div", { class: "n" }, n), el("div", { class: "l" }, l)))));
  C.scenarios.forEach(sc => {
    const card = el("div", { class: "card", style: "margin-bottom:14px" });
    card.append(el("h3", { style: "margin-top:0" }, sc.title), el("p", { class: "small", html: sc.description }));
    card.append(el("div", { class: "kpis" }, ...sc.stats.map(([n, l]) => el("div", { class: "kpi" }, el("div", { class: "n" }, n), el("div", { class: "l" }, l)))));
    if (sc.diff_tool) card.append(el("p", { class: "note", html: sc.diff_tool }));
    sc.changes.forEach(ch => {
      card.append(el("div", { class: "card", style: "margin:8px 0;background:#fcfbf7" },
        el("div", { class: "small" }, ch.where),
        el("div", { html: `<span class="small">before (${esc(sc.before_label)}):</span> ${ch.before_html}` }),
        el("div", { html: `<span class="small">after (${esc(sc.after_label)}):</span> ${ch.after_html}` }),
        ch.doc_after ? el("button", { class: "link", onclick: () => { show("b"); loadDoc(ch.doc_after, ch.block_after); } }, "open the changed block in B") : null));
    });
    if (sc.answer) card.append(el("div", { class: "ans", html: sc.answer }));
    if (sc.unified) card.append(el("details", {}, el("summary", {}, "raw difffold unified diff (excerpt)"), el("pre", { class: "md" }, sc.unified)));
    root.append(card);
  });
}

/* ---------- Improvement history ---------- */
function viewH() {
  const root = $("#view-h");
  root.append(el("h2", {}, "Improvement history"), el("p", { class: "sub", html: S.history.intro }));
  S.history.items.forEach(h => {
    const c = el("div", { class: "card hist" }, el("h3", { html: h.title }));
    const dl = el("dl", { class: "row", style: "display:grid;margin:0" });
    [["failure", h.failure], ["cause", h.cause], ["change", h.change], ["before", h.before], ["after", h.after], ["status", h.status], ["artifacts", h.artifacts]].forEach(([k, v]) => { if (v) { dl.append(el("dt", { style: "color:var(--mute);grid-column:1" }, k), el("dd", { style: "margin:0;grid-column:2", html: v })); } });
    dl.style.gridTemplateColumns = "100px 1fr"; dl.style.gap = "4px 12px";
    root.append(c); c.append(dl);
  });
}

/* ---------- Sources ---------- */
function viewS() {
  const root = $("#view-s"), m = S.manifest;
  root.append(el("h2", {}, "Sources, licences and what was excluded"), el("p", { class: "sub" }, "One record per source. Permission is recorded before any bulk fetch; where it is unknown the source is excluded and not worked around."));
  const t = el("table", { class: "t" }, el("thead", {}, el("tr", {}, ...["source", "status", "access", "licence / terms", "robots (observed)", "permission", "checked"].map(h => el("th", {}, h)))));
  const tb = el("tbody");
  m.sources.forEach(s => {
    const rb = s.robots ? (s.robots.rules || s.robots.observed || "") + (s.robots.probe ? ` [HTTP ${s.robots.probe.status}]` : "") : "";
    tb.append(el("tr", {}, el("td", {}, el("b", {}, s.name), s.operator ? el("div", { class: "small" }, s.operator) : null), el("td", {}, s.status), el("td", {}, s.access || ""),
      el("td", {}, s.licence ? s.licence.name : "", s.licence && s.licence.text_link ? el("div", { class: "small" }, s.licence.text_link) : null), el("td", { class: "small" }, rb),
      el("td", { class: "small" }, "required: " + String(s.permission_required) + "; granted by: " + (s.permission_granted_by || "unknown")), el("td", {}, s.date_checked)));
    if (s.why_not_used) tb.append(el("tr", {}, el("td", { colspan: 7, class: "small", style: "background:#faf9f5" }, "Why not used: " + s.why_not_used)));
  });
  t.append(tb); root.append(el("div", { style: "overflow:auto" }, t));
  root.append(el("h3", {}, "Collection inventory (expected vs found)"), el("p", { class: "small" }, `Expected ${m.inventory.expected} titles (the Register API's own count for the query); found ${m.inventory.found}. ${m.documents.length} documents acquired; routes: ` + Object.entries(m.routes).map(([r, n]) => `${r} ${n}`).join(", ") + "."));
  const it = el("table", { class: "t" }, el("thead", {}, el("tr", {}, ...["title", "id", "type", "status at check", "documents"].map(h => el("th", {}, h)))));
  const ib = el("tbody"); m.inventory.titles.forEach(x => ib.append(el("tr", {}, el("td", {}, x.name), el("td", { class: "small" }, x.id), el("td", {}, x.collection), el("td", {}, x.status), el("td", {}, x.n_docs))));
  it.append(ib); root.append(el("div", { style: "max-height:420px;overflow:auto" }, it));
  root.append(el("h3", {}, "Every acquired document"), el("p", { class: "small" }, "Route, size and SHA-256 for each document; the first column opens the document in view B where a structured view was bundled."));
  const dt = el("table", { class: "t" }, el("thead", {}, el("tr", {}, ...["file", "route (after)", "route (baseline, webfold 0.1.0)", "bytes", "sha256 (prefix)", "note"].map(h => el("th", {}, h)))));
  const db = el("tbody"); m.documents.forEach(x => db.append(el("tr", {}, el("td", { class: "small" }, x.showcase ? el("button", { class: "link", onclick: () => { show("b"); loadDoc(x.id); } }, x.id) : x.id), el("td", {}, el("span", { class: "tag " + x.route.split(":")[0] }, x.route)), el("td", {}, el("span", { class: "tag " + (x.route_baseline || "").split(":")[0] }, x.route_baseline || "")), el("td", {}, fmtB(x.bytes)), el("td", { class: "small" }, x.sha256.slice(0, 12)), el("td", { class: "small" }, short((x.warnings || []).join("; ") || x.failure || "", 120)))));
  dt.append(db); root.append(el("div", { style: "max-height:420px;overflow:auto" }, dt));
}
main();
