// PAGE: Repo images (Webfold brand)
// Webfold brand tokens (DESIGN.md / brand/tokens.css): strictly monochrome, hairlines, radius 0, no shadows, no gradients.
// Fonts: Geist (SemiBold for display, Regular for text), Geist Mono for labels. Dark theme.
const BG = '#0a0a0a', S1 = '#171717', S2 = '#262626', LN = '#333333', LS = '#858585', TX = '#fafafa', TD = '#a3a3a3';
const GF = 'Geist', GM = 'Geist Mono';
function tx(content, o) {
  const n = { type: 'text', name: 't:' + String(content).slice(0, 20), content: String(content), fontFamily: o.mono ? GM : GF, fontSize: o.s, fontWeight: o.w || 400, fill: SOL(o.c || TX), lineHeight: o.lh || 1.2, x: o.x, y: o.y };
  if (o.ls) n.letterSpacing = o.ls;
  if (o.width) { n.textGrowth = 'fixed-width'; n.width = o.width; }
  return n;
}
function R(name, x, y, w, h, o) { o = o || {}; return { type: 'rectangle', name: name, x: Math.max(0.01, x), y: Math.max(0.01, y), width: w, height: h, fill: o.fill ? SOL(o.fill) : [], stroke: o.c ? STK(o.c, o.th || 1) : undefined }; }
function P(name, pts, o) { // closed or open polyline; path d is local to its bounding box
  o = o || {};
  const xs = pts.map((p) => p[0]), ys = pts.map((p) => p[1]);
  const x0 = Math.min.apply(null, xs), y0 = Math.min.apply(null, ys), x1 = Math.max.apply(null, xs), y1 = Math.max.apply(null, ys);
  const d = pts.map((p, i) => (i ? 'L' : 'M') + ' ' + (Math.round((p[0] - x0) * 100) / 100) + ' ' + (Math.round((p[1] - y0) * 100) / 100)).join(' ') + (o.open ? '' : ' Z');
  return { type: 'path', name: name, x: Math.max(0.01, x0), y: Math.max(0.01, y0), width: Math.max(1, x1 - x0), height: Math.max(1, y1 - y0), d: d, fill: o.fill ? SOL(o.fill) : [], stroke: STK(o.c || TX, o.th || 1) };
}
const L = (name, x0, y0, x1, y1, c, th) => P(name, [[x0, y0], [x1, y1]], { open: true, c: c, th: th });
// the mark: five facets, 1060 x 480 box
function mark(x, y, w, c) {
  const m = w / 1060, th = Math.max(2, 20 * m);
  const f = (a) => a.map((p) => [x + p[0] * m, y + p[1] * m]);
  return [
    P('facet1', f([[22, 7], [270, 150], [295, 208], [138, 340]]), { c: c, th: th }),
    P('facet2', f([[138, 340], [295, 208], [527, 28], [527, 265]]), { c: c, th: th }),
    P('facet3', f([[138, 340], [340, 462], [527, 265]]), { c: c, th: th }),
    P('facet4', f([[527, 28], [763, 210], [698, 458], [527, 265]]), { c: c, th: th }),
    P('facet5', f([[785, 150], [1040, 3], [923, 332], [698, 458]]), { c: c, th: th }),
  ];
}
// a page with a folded corner (fc = fold size); optional ruled lines
function page(k, name, x, y, w, h, o) {
  o = o || {}; const fc = (o.fc || 16) * k, c = o.c || LS, th = o.th || 1;
  const kids = [
    P(name + ':sheet', [[x, y], [x + w - fc, y], [x + w, y + fc], [x + w, y + h], [x, y + h]], { c: c, th: th }),
    P(name + ':fold', [[x + w - fc, y], [x + w - fc, y + fc], [x + w, y + fc]], { c: c, th: th, fill: S2 }),
  ];
  (o.lines || []).forEach((ln, i) => kids.push(R(name + ':rule' + i, x + 12 * k, y + (o.ly || 28) * k + i * (o.lg || 12) * k, (ln) * k, o.lt || 2, { fill: i === 0 && o.head ? TX : (o.lc || '#4d4d4d') })));
  return kids;
}
function card(name, W, H, k, kids) {
  const m = 24 * k, fc = 40 * k;
  const frame = P('frame', [[m, m], [W - m - fc, m], [W - m, m + fc], [W - m, H - m], [m, H - m]], { c: LN, th: 1 });
  const fold = P('fold', [[W - m - fc, m], [W - m - fc, m + fc], [W - m, m + fc]], { c: LN, th: 1, fill: S2 });
  return { type: 'frame', name: name, x: 0, y: 0, width: W, height: H, layout: 'none', fill: SOL(BG), children: [frame, fold].concat(kids) };
}
function left(k, W, H, name, tagline, tag2) {
  const sz = Math.min(120, Math.floor(560 / (name.length * 0.55)));
  const ny = 232, kids = [];
  mark(72 * k, 62 * k, 64 * k, TX).forEach((n) => kids.push(n));
  kids.push(tx('Webfold', { x: 148 * k, y: 62 * k, s: 24 * k, w: 600, ls: -0.5 * k, c: TX, lh: 1.15 }));
  kids.push(tx(name, { x: 68 * k, y: ny * k, s: sz * k, w: 600, ls: -0.035 * sz * k, c: TX, lh: 1.0 }));
  kids.push(tx(tagline, { x: 72 * k, y: (ny + sz + 30) * k, s: 28 * k, c: TD, lh: 1.35, width: 540 * k }));
  if (tag2) {
    kids.push(R('badge', 72 * k, (ny + sz + 30 + 38 * 2 + 40) * k, 188 * k, 32 * k, { c: LS, th: 1 }));
    kids.push(tx(tag2, { x: 86 * k, y: (ny + sz + 30 + 38 * 2 + 49) * k, s: 14 * k, mono: true, ls: 1.2 * k, c: TX, lh: 1.1 }));
  }
  kids.push(tx('GITHUB.COM/WEBFOLD-AI/' + name.toUpperCase(), { x: 72 * k, y: H - 24 * k - 62 * k, s: 14 * k, mono: true, ls: 1.2 * k, c: TD, lh: 1.1 }));
  return kids;
}
// ---- illustrations (coordinates in the 1280 x 640 design box, scaled by k) ----
function artWebfold(k) {
  const o = [], docX = 1010, docY = 200, dw = 170, dh = 230;
  for (let i = 0; i < 5; i++) {
    const px = 716 + (i % 2) * 46, py = 100 + i * 88;
    page(k, 'page' + i, px * k, py * k, 100 * k, 76 * k, { fc: 14, lines: [60, 44], ly: 22, lg: 11, c: LS }).forEach((n) => o.push(n));
    o.push(L('feed' + i, (px + 100) * k, (py + 38) * k, docX * k, (docY + 52 + i * 31) * k, LS, 1));
    o.push(R('node' + i, (docX - 3) * k, (docY + 52 + i * 31 - 3) * k, 6 * k, 6 * k, { fill: TX }));
  }
  page(k, 'markdown', docX * k, docY * k, dw * k, dh * k, { fc: 26, c: TX, th: 2, lines: [96, 120, 100, 126, 84, 110, 92], head: true, ly: 30, lg: 22, lt: 3, lc: LS }).forEach((n) => o.push(n));
  o.push(tx('MARKDOWN', { x: (docX + 12) * k, y: (docY + dh + 14) * k, s: 13 * k, mono: true, ls: 1.1 * k, c: TD }));
  o.push(tx('WEB PAGES', { x: 716 * k, y: (100 + 5 * 88 + 6) * k, s: 13 * k, mono: true, ls: 1.1 * k, c: TD }));
  return o;
}
function artCorpus(k) {
  const o = [], names = ['EXTRACT', 'SCAN / REDACT', 'ONTOLOGY', 'CORPUS', 'ADAPT', 'AIBOM'], x = 730, w = 440, h = 50, g = 18, y0 = 112;
  names.forEach((nm, i) => {
    const y = y0 + i * (h + g), last = i === 5;
    o.push(R('stage' + i, x * k, y * k, w * k, h * k, { c: last ? TX : LS, th: last ? 2 : 1 }));
    o.push(tx('0' + (i + 1), { x: (x + 18) * k, y: (y + 18) * k, s: 14 * k, mono: true, ls: 1.1 * k, c: TD, lh: 1.1 }));
    o.push(tx(nm, { x: (x + 64) * k, y: (y + 17) * k, s: 16 * k, mono: true, ls: 1.2 * k, c: TX, lh: 1.1 }));
    if (i === 1) { o.push(R('redact1', (x + 250) * k, (y + 17) * k, 120 * k, 16 * k, { fill: TX })); o.push(R('redact2', (x + 380) * k, (y + 17) * k, 36 * k, 16 * k, { fill: TX })); }
    if (i < 5) o.push(L('link' + i, (x + 40) * k, (y + h) * k, (x + 40) * k, (y + h + g) * k, TX, 2));
  });
  return o;
}
function artWire(k) {
  const o = [], fm = ['JSON', 'YAML', 'TOON', 'POML', 'RDF', 'BINARY'], bx = 706, bw = 130, bh = 40, bg = 18, y0 = 150, tx0 = 1030, ty0 = 230, tw = 160, th_ = 160;
  fm.forEach((nm, i) => {
    const y = y0 + i * (bh + bg);
    o.push(R('fmt' + i, bx * k, y * k, bw * k, bh * k, { c: LS }));
    o.push(tx(nm, { x: (bx + 16) * k, y: (y + 13) * k, s: 14 * k, mono: true, ls: 1.2 * k, c: TX, lh: 1.1 }));
    const ty = ty0 + 22 + i * 23;
    o.push(L('conv' + i, (bx + bw) * k, (y + bh / 2) * k, tx0 * k, ty * k, LS, 1));
    o.push(R('port' + i, (tx0 - 3) * k, (ty - 3) * k, 6 * k, 6 * k, { fill: TX }));
  });
  page(k, 'term', tx0 * k, ty0 * k, tw * k, th_ * k, { fc: 26, c: TX, th: 2 }).forEach((n) => o.push(n));
  o.push(tx('Term', { x: (tx0 + 22) * k, y: (ty0 + 56) * k, s: 40 * k, w: 600, ls: -1.2 * k, c: TX, lh: 1.0 }));
  o.push(tx('ONE TYPE', { x: (tx0 + 24) * k, y: (ty0 + 112) * k, s: 13 * k, mono: true, ls: 1.1 * k, c: TD }));
  o.push(tx('ZERO-COPY BINARY FORMAT', { x: 706 * k, y: (y0 + 6 * (bh + bg) + 0) * k, s: 13 * k, mono: true, ls: 1.1 * k, c: TD }));
  return o;
}
function artTrain(k) {
  const o = [], nx = [730, 850, 970], ny = [112, 202, 292], s = 44;
  for (let a = 0; a < 3; a++) {
    for (let b = 0; b < 2; b++) { o.push(L('row' + a + b, (nx[b] + s) * k, (ny[a] + s / 2) * k, nx[b + 1] * k, (ny[a] + s / 2) * k, LS, 1)); o.push(L('col' + a + b, (nx[a] + s / 2) * k, (ny[b] + s) * k, (nx[a] + s / 2) * k, ny[b + 1] * k, LS, 1)); }
  }
  for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) {
    const c = (i === 1 && j === 1);
    o.push(R('worker' + i + j, nx[i] * k, ny[j] * k, s * k, s * k, { fill: c ? TX : undefined, c: c ? TX : LS, th: c ? 2 : 1 }));
  }
  o.push(tx('WORKERS', { x: 1040 * k, y: 124 * k, s: 13 * k, mono: true, ls: 1.1 * k, c: TD }));
  [['COST', 400], ['ENERGY', 462]].forEach((m) => {
    o.push(tx(m[0], { x: 730 * k, y: (m[1] - 2) * k, s: 14 * k, mono: true, ls: 1.2 * k, c: TX, lh: 1.1 }));
    o.push(R('meter-' + m[0], 830 * k, m[1] * k, 340 * k, 16 * k, { c: LS }));
    for (let t = 1; t < 10; t++) o.push(L('tick' + m[0] + t, (830 + t * 34) * k, (m[1] + 10) * k, (830 + t * 34) * k, (m[1] + 16) * k, LS, 1));
  });
  o.push(tx('ACCOUNTED PER RUN', { x: 830 * k, y: 500 * k, s: 13 * k, mono: true, ls: 1.1 * k, c: TD }));
  return o;
}
const SPEC = [
  ['webfold', 'Search, crawl and convert the web.', null, artWebfold],
  ['corpusforge', 'One command line for corpus governance.', null, artCorpus],
  ['wirefold', 'Parse every format into one Term.', null, artWire],
  ['webtrainer', 'Distributed transformer training in Rust, with cost and energy accounting.', 'RESEARCH PREVIEW', artTrain],
];
SPEC.forEach((s, i) => {
  const W = 1280, H = 640, k = 1;
  const kids = left(k, W, H, s[0], s[1], s[2]).concat(s[3](k));
  const f = card('social-card ' + s[0], W, H, k, kids); f.x = 0; f.y = i * 700;
  I(null, f);
});
{ // webfold README banner, 1774 x 887 (same 2:1 design scaled)
  const k = 1774 / 1280, W = 1774, H = 887;
  const kids = left(k, W, H, 'webfold', 'Search, crawl and convert the web.', null).concat(artWebfold(k));
  const f = card('webfold-banner', W, H, k, kids); f.x = 1400; f.y = 0; I(null, f);
}
