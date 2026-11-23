# Search-engine scope — the meta search, tab by tab

> **Owner:** platform team. **Date:** 2026-11-21. **Status:** scope accepted, tiering
> agreed, implementation to be planned.
>
> **Pairs with:** `webfold-dag/planning/arxiv-corpus-pipeline.md` (the local-corpus
> path) and the `webfold-dag/reports/h2h-*` set (the retrieval comparisons).

---

## 0. What this is

`webfold search --consensus` currently knows **eight** engines, all of them
JSON/Atom APIs plus two HTML scrapers. The market's reference meta-search engine
configures **261** services across **10** tabs, of which **80** are enabled by
default. This document fixes the scope webfold's meta search is to cover, and
the order it is to be built in.

The 261 are **not** 261 independent indexes. The count includes verticals of one
platform (Google Images against Google News), several search modes of one
platform, and specialist services (dictionaries, currency, reverse-image
search). What is actually being bought is four things:

1. breadth of *index families* — so the agreement-weighted consensus in
   `src/search/consensus.rs` has something to agree about;
2. vertical and specialist surfaces (news, code, scholarly, images, maps) that
   the general engines do not cover well;
3. reusable adapter families for sites that expose the same interface
   (MediaWiki, Discourse, Gitea, GitLab, JSON, XPath);
4. per-engine capability handling — pagination, locale, safe search, time
   ranges, timeouts, weights, proxies, retries, tokens.

A configured engine is not an enabled engine, and a documented adapter is not a
live reliability guarantee. Both are true here and both must be visible in
webfold's own configuration.

---

## 1. The registry model

webfold's engine set becomes a **registry** with the same shape the reference
implementation uses, so an operator can map their mental model onto ours:

| concept | webfold |
|---|---|
| engine definition | `EngineSpec` in `src/search/engine/` — name, tab, families, request builder, parser, capabilities, default weight, timeout, enabled |
| engine configuration | a section per engine in webfold's `config.toml`, with `enabled` per engine and the capability overrides |
| the set that runs | the enabled subset of the registry, resolved at startup, with per-engine weight and timeout |
| the answer | `src/search/consensus.rs` ranks the enabled engines' answers by family agreement |

Two rules the registry must hold:

* **One engine, one place.** An engine's request construction and its parser
  live with the engine, not in the caller. The caller asks the registry for
  "the enabled engines for tab X" and gets back results it can rank.
* **A disabled engine is invisible**, not an error: it is not called, it does
  not appear in the engine report, and it costs nothing.

## 2. Capability metadata

Per engine, declared rather than discovered:

`pagination` (offset/cursor/page), `locale` (fixed or parameterised),
`safe_search` (supported / unsupported / forced), `time_range`, `timeout`,
`weight`, `proxy`, `retries`, `token` (where the engine needs one), `results_per_page`.

An engine that does not support a capability says so, and the caller does not
ask it for that capability. This is the difference between a scope of 261
services and 261 services that work.

## 3. The tabs, and the order they are built in

The owner has fixed the order: **General, News, IT/software/code, Images
first; the rest after.** Every tab gets the same treatment — registry entry,
capability metadata, configuration section, parser tests — so the later tabs
are a matter of adding engines, not adding machinery.

### Tier 1 — General, News, IT/software/code, Images

**General — main web engines**
Bing, Brave, DuckDuckGo, Google, Google CSE, Qwant, Yahoo, Seznam (CZ),
Naver (KO)

**General — other web engines and discovery**
Boardreader, CrowdView, DuckDuckGo Definitions, DuckDuckGo Web, Encyclosearch,
Fastbot, Fireball, Fynd, Gabanza, GMX, Mwmbl, PrivacyWall, ResultHunter,
TuskSearch, Vuhuv, YaCy, Yandex, Yep, ZapMeta

**General — regional and language-specific**
search.ch (CH), bpb (DE), Reloado (DE), Wikimini (FR), ABC Nyheter (NO),
360Search (ZH), Baidu (ZH), Quark (ZH), Sogou (ZH)

**General — blogs and independent sites**
SearchMySite, Wiby

**General — books, Wikimedia, translation, other query types**
Open Library; Wikibooks, Wikiquote, Wikisource, Wikispecies, Wikiversity,
Wikivoyage, Wikidata, Wikipedia; DictZone, Lingva, Mozhi, MyMemory Translated;
currency conversion, TinEye reverse-image search, WolframAlpha

**News — engine verticals**
Bing News, Brave News, DuckDuckGo News, Fireball News, Google News,
Qwant News, TuskSearch News

**News — publishers and collections**
Wikinews, Reuters, Tagesschau (DE), ANSA (IT), Il Post (IT), Naver News (KO),
Sogou WeChat (ZH)

**IT, software, code and technical knowledge — applications and packages**
APKMirror, Apple App Store, F-Droid, Google Play Apps; Alpine Linux Packages,
CachyOS Packages, Void Linux; crates.io, Docker Hub, Hex, Hoogle, lib.rs,
MetaCPAN, npm, NuGet, Packagist, pkg.go.dev, pub.dev, PyPI, RubyGems

**IT — repositories, models and datasets**
Bitbucket, Codeberg, Gitea.com, GitHub, GitLab, Hugging Face models,
Hugging Face datasets, Hugging Face Spaces, Ollama, SourceHut

**IT — Q&A, documentation and communities**
Ask Ubuntu, Stack Overflow, Super User; Caddy Community, discuss.python.org,
Pi-hole Community; Arch Linux Wiki, Free Software Directory, Gentoo Wiki,
NixOS Wiki; Mankier, MDN, Microsoft Learn, National Vulnerability Database;
Anaconda, Habr, Hacker News, Lobste.rs, Baidu Kaifa (ZH)

**Images — engine verticals**
Bing Images, Brave Images, Google CSE Images, Google Images, Qwant Images,
DuckDuckGo Images, PrivacyWall Images, ResultHunter Images, Sogou Images,
TuskSearch Images, Vuhuv Images, YaCy Images, Yandex Images

**Images — regional verticals**
Naver Images (KO), Baidu Images (ZH), Quark Images (ZH)

**Images — collections and platforms**
Art Institute of Chicago, ArtStation, FindFiles Images, FindThatMeme, Flickr,
Frinkiac, Giphy, Imgur, Ipernity, Openverse, Pinterest, Public Domain Image
Archive, Wikimedia Commons Images

**Images — icons**
Devicons, Flaticon, Iconify, Lucide, Material Icons, selfh.st Icons, UXWing

### Tier 2 — the rest

**Videos** — engine verticals (Bing, Brave, Google, Qwant, DuckDuckGo, 360Search,
Fireball, PrivacyWall, TuskSearch, Vuhuv) and platforms (Bilibili, BitChute,
Dailymotion, FindFiles, Google Play Movies, media.ccc.de, Odysee, PeerTube,
Pixabay, Rumble, Sepia Search, Vimeo, Wikimedia Commons, YouTube) and regional
(MediathekViewWeb DE, INA FR, Niconico JA, Naver KO, AcFun ZH, iQIYI ZH,
Sogou ZH).

**Maps and location** — Apple Maps, OpenStreetMap, Photon.

**Music and audio** — Genius (lyrics), Radio Browser, Bandcamp, Deezer,
FindFiles Music, Mixcloud, SoundCloud, Wikimedia Commons Audio, Yandex Music,
YouTube.

**Science and research** — arXiv, Crossref, Europe PMC, Google Scholar,
OpenAlex, PubMed, Semantic Scholar; OpenAIRE Datasets, OpenAIRE Publications;
PDBe, Wikispecies.

**Files, books and torrents** — Anna's Archive, Library Genesis; 1337x, BT4G,
BTDigg, FindFiles, Kickass, Nyaa, OpenRepos, The Pirate Bay, SolidTorrents,
Tokyo Toshokan; Wikimedia Commons Files.

**Social media and forums** — 9GAG, Boardreader, Lemmy Comments, Lemmy
Communities, Lemmy Posts, Lemmy Users, Mastodon Hashtags, Mastodon Users,
Tootfinder.

### Beyond the configured list — the adapters the reference implementation also documents

Search/retrieval APIs: Exa API, Jina, Kagi, Marginalia Search, Yandex Search
API. Research/publishing: Astrophysics Data System, CORE, Springer Nature.
Other specialised sources: 500px, ChinaSo, Geizhals, Matrix Rooms Search,
Moviepilot, ReaderFunded, Repology, Z-Library. Self-hosted and private
sources: Azure Resources, GitHub Code, Piped, Recoll, Torznab, Tube Archivist.
Generic connectors: XPath, JSON, MediaWiki, Discourse, Gitea, GitLab. Local and
offline: command-line engines, SQL engines, NoSQL databases, local search APIs.

These are **in scope for the registry shape** — each becomes an engine entry or
an adapter family — but they are not part of Tier 1.

---

## 4. What the meta search does with all of this

The consensus in `src/search/consensus.rs` ranks by **how many independent index
families** returned a URL, with a relevance screen that drops an engine whose
answer does not overlap the query. Three consequences follow, and they are the
reason the scope matters:

* **Breadth is the product.** With eight engines, most of them JSON/Atom APIs
  over the same corpus, there is little to agree about. With the general tab
  covered, the family map (`duckduckgo`/`bing`/`yahoo` → one index family,
  `ecosia`/`google`/`startpage` → another) becomes meaningful, and the
  agreement-weighted ranking starts separating real agreement from one engine
  being lucky.
* **A blocked engine costs latency.** The measurement on the reconstructed
  100-query set was a 4101 ms median and a 20 s p95 with the full profile,
  against 388 ms single-engine: the call waits for the slowest engine, and a
  captcha is the slowest answer there is. An engine that has been seen to be
  blocked must not set the p95. Per-engine state, a circuit breaker and a
  per-engine deadline belong with the registry.
* **Specialist tabs change what "search" means.** A code question wants
  GitHub, crates.io and MDN, not a general web SERP; a legal question wants
  official sources; an image query wants the image verticals. Tab selection is
  therefore part of the query plan, not a separate command — the classifier
  in `src/search/plan/` picks the tab, and the registry answers it.

---

## 5. Ground rules

* The core stays **zero-dependency**: no `keyphrases`, no `nlprule`, no
  `tantivy`, no `rig`. Anything wanted from those is built here, on
  `apeiron`, `wirefold`, `hashtrinity`, `iotadb` and `difffold`.
* Rust edition 2024; `cargo deny` and `cargo audit` are a blocking gate.
* Gates: `file-length <= 1500` physical lines, `dir-fanout <= 12` immediate
  source files per directory, for anything not registered in `exempt.txt`.
* Every engine ships with: a request builder, a parser, a capability
  declaration, a configuration section, and a parser test over a **saved
  fixture** of the engine's own answer — never a live call in a test.
* No credential is required for an engine to be enabled. An engine that needs
  a token says so in its capability metadata and is disabled by default until
  a token is configured.
* Nothing in this document is a measured result. Engine reachability from any
  particular host is not established by the existence of an adapter.
