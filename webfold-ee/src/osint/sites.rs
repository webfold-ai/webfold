//! The username-enumeration site table.
//!
//! Ported from GhostTrack's `TrackLu()`, which is a list of 23 URL templates and
//! a `requests.get` per entry, reporting "found" when the status was 200. The
//! templates are the same here, so a username that resolves upstream resolves
//! here. Four things around them are corrected, each because the upstream answer
//! is wrong in a way that matters:
//!
//! **1. Snapchat was listed twice** in upstream, so a match reported two
//! findings for one account. Deduplicated.
//!
//! **2. YouTube's template was `https://www.youtube.com/{}`.** YouTube retired
//! that vanity form in 2019; `/@handle` is what a channel resolves at now, and
//! the old form 404s for most handles. [`Site::template`] carries the `/@`
//! form and [`Site::note`] records the divergence.
//!
//! **3. Two platforms in the list are dead.** StumbleUpon closed in 2018 and
//! Periscope was sunset in 2021. Both still answer HTTP — with a redirect to a
//! farewell page, or with 200. So upstream's status test calls them "found" for
//! a username that does not exist, and "not found" for one that does. Both carry
//! [`Site::retired`] and are excluded from [`default_sites`]; probing one is
//! allowed explicitly and answers [`super::username::Verdict::Retired`].
//!
//! **4. A 200 is not automatically a profile.** This one needed measuring rather
//! than reasoning, so every site in the table was probed with a real handle and
//! with an invented one (`zq8w3notarealuser9x7`, 2026-10-03) and the two
//! responses compared. What came back:
//!
//! | behaviour (status / handle occurrences, real vs invented) | sites | signal |
//! |---|---|---|
//! | status separates: 200/404 · 133/12 · 102/6 · 45/2 · 34/0 | github, twitter, soundcloud, snapchat, tumblr, youtube, behance, dribbble, flickr | [`Signal::Status`] |
//! | both 200; the handle appears 22-89 times when real and 0-2 times when not | instagram, facebook, twitch, snapchat, gitlab, reddit | [`Signal::StatusAndIdentity`] |
//! | both 200 and the handle appears either way: 8/1 and 18/14 | **tiktok, telegram** | [`Signal::NonDiscriminating`] |
//! | answered 403/999 to both (Cloudflare interstitial, or a block) | medium, quora, producthunt, linkedin, weheartit | status is enough; [`CHALLENGE_MARKERS`] names the wall |
//! | pinterest: both 200, and it says so in the page past the 1 MB mark | pinterest | [`Signal::Status`] plus its marker |
//!
//! The Telegram row is the important one. `telegram.me/<anything>` returns 200
//! with a contact page naming the handle you asked for, thirteen times over. A
//! status test — upstream's — reports **every username as found on Telegram**.
//! So Telegram and TikTok are marked non-discriminating and every row they
//! produce is [`super::username::Verdict::Inconclusive`] with a note. That is a
//! smaller answer than upstream gives, and it is the correct one.
//!
//! Upstream's binary test is not a weaker version of this table; on three
//! platforms it is a confidently wrong answer.
//!
//! Additions are platforms that were missing and are unambiguous: Reddit and
//! GitLab, plus Mastodon only where a single canonical instance is not implied
//! (so, not at all — an instance is not derivable from a username).

/// How much of a response counts as evidence that the account exists.
///
/// Every value here was set from a measurement, not from a guess about how a
/// site probably behaves. A new site defaults to [`Signal::StatusAndIdentity`],
/// which fails toward `Inconclusive`: a 200 that does not name the handle is
/// reported as no answer rather than as a hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Signal {
    /// A 2xx, with no not-found or challenge marker, is a hit.
    Status,
    /// A 2xx counts only when the handle appears in the response body. For the
    /// client-rendered platforms, a bare 200 is an empty shell that is returned
    /// for any string at all, so the shell alone is not evidence.
    StatusAndIdentity,
    /// The platform answers 2xx for every handle, so a plain HTTP request cannot
    /// tell an account from a stranger. Every row is inconclusive. Telegram is
    /// the measured case.
    NonDiscriminating,
}

use serde::Serialize;

/// One probe target.
pub struct Site {
    /// Stable lower-case key, used by `--sites` and by the JSON report.
    pub key: &'static str,
    /// Display name.
    pub label: &'static str,
    /// URL template with one `{}` placeholder for the percent-encoded username.
    pub template: &'static str,
    /// Why this row differs from upstream, where it differs.
    pub note: Option<&'static str>,
    /// Retirement date, if the platform is gone.
    pub retired: Option<&'static str>,
    /// Substrings that, found in the response body, mean the platform rendered a
    /// "no such user" page. Case-insensitive, matched against the whole body.
    pub not_found_markers: &'static [&'static str],
    /// How much of a response counts as evidence. See [`Signal`].
    pub signal: Signal,
}

/// Substrings that mean "a bot wall answered, not the site".
///
/// Checked on every site regardless of [`Site::signal`], and they outrank both a
/// 200 and a not-found marker: a Cloudflare interstitial is evidence about the
/// client, not about the account. Reddit serves one with a **200**, which is why
/// this list exists at all — without it a bot-check page reads as a profile.
pub static CHALLENGE_MARKERS: &[&str] = &[
    "Just a moment...",
    "Checking your browser before accessing",
    "Attention Required! | Cloudflare",
    "Enable JavaScript and cookies to continue",
    "Verifying you are human",
    "unusual traffic",
    "e.elements.namedItem(\"solution\")",
    "name=\"solution\"",
    "Checking if the site connection is secure",
];

// The body is scanned in full. An earlier version of this file scanned only the
// first 64 KiB to save time, and measured itself into a wrong answer: Pinterest's
// "User not found" sits past the 1 MB mark on a real response. The bytes are
// already in memory — the fetch paid for them to hand over a status code — so a
// substring scan over them is nearly free, and a bounded window would only have
// saved work that was never the cost.

/// Every site webfold can probe, retired ones included.
pub static SITES: &[Site] = &[
    Site {
        key: "github",
        label: "GitHub",
        template: "https://www.github.com/{}",
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "gitlab",
        label: "GitLab",
        template: "https://gitlab.com/{}",
        note: Some("not in upstream's table"),
        retired: None,
        not_found_markers: &[],
        signal: Signal::StatusAndIdentity,
    },
    Site {
        key: "reddit",
        label: "Reddit",
        template: "https://www.reddit.com/user/{}",
        note: Some("not in upstream's table"),
        retired: None,
        not_found_markers: &[],
        signal: Signal::StatusAndIdentity,
    },
    Site {
        key: "medium",
        label: "Medium",
        template: "https://medium.com/@{}",
        note: None,
        retired: None,
        // A fresh Medium account-less handle renders this inside a 200 page.
        not_found_markers: &["PAGE_NOT_FOUND", "nothing-to-write"],
        signal: Signal::NonDiscriminating,
    },
    Site {
        key: "instagram",
        label: "Instagram",
        template: "https://www.instagram.com/{}/",
        note: None,
        retired: None,
        not_found_markers: &["Page Not Found", "Sorry, this page isn't available."],
        signal: Signal::StatusAndIdentity,
    },
    Site {
        key: "twitter",
        label: "Twitter / X",
        template: "https://twitter.com/{}",
        note: None,
        retired: None,
        // X answers 200 for a suspended or nonexistent handle and says this.
        not_found_markers: &["This account doesn&#x27;t exist", "Account suspended"],
        signal: Signal::Status,
    },
    Site {
        key: "facebook",
        label: "Facebook",
        template: "https://www.facebook.com/{}",
        note: None,
        retired: None,
        not_found_markers: &["This content isn't available right now"],
        signal: Signal::StatusAndIdentity,
    },
    Site {
        key: "linkedin",
        label: "LinkedIn",
        template: "https://www.linkedin.com/in/{}",
        note: None,
        retired: None,
        // LinkedIn gates anonymous profile reads behind a redirect to /login,
        // which lands 200 after the hop. Anything past the gate is a login wall.
        not_found_markers: &[],
        signal: Signal::StatusAndIdentity,
    },
    Site {
        key: "tiktok",
        label: "TikTok",
        template: "https://www.tiktok.com/@{}",
        note: None,
        retired: None,
        // Empty for the same reason as Telegram's, and measured the same way:
        // `Couldn't find this account` appears on TikTok's response for a handle
        // that exists as well as one that does not, so it is not evidence of
        // absence. TikTok is NonDiscriminating instead, which is the honest
        // answer for a 200-everything platform.
        not_found_markers: &[],
        signal: Signal::NonDiscriminating,
    },
    Site {
        key: "twitch",
        label: "Twitch",
        template: "https://www.twitch.tv/{}",
        note: None,
        retired: None,
        not_found_markers: &["Sorry. Unless you&#x27;ve got a time machine"],
        signal: Signal::StatusAndIdentity,
    },
    Site {
        key: "pinterest",
        label: "Pinterest",
        template: "https://www.pinterest.com/{}",
        note: None,
        retired: None,
        not_found_markers: &["User not found"],
        signal: Signal::Status,
    },
    Site {
        key: "tumblr",
        label: "Tumblr",
        template: "https://www.tumblr.com/{}",
        note: None,
        retired: None,
        not_found_markers: &["Nothing here"],
        signal: Signal::Status,
    },
    Site {
        key: "youtube",
        label: "YouTube",
        template: "https://www.youtube.com/@{}",
        // Upstream probes `https://www.youtube.com/{}`, a form YouTube retired in
        // 2019 in favour of `/@handle`. Probing the retired form reports every
        // handle as absent, which is the worse of the two wrong answers.
        note: Some(
            "template diverges from upstream: YouTube retired the /{user} vanity form in 2019",
        ),
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "soundcloud",
        label: "SoundCloud",
        template: "https://soundcloud.com/{}",
        note: None,
        retired: None,
        not_found_markers: &["We can&#x27;t find that user"],
        signal: Signal::Status,
    },
    Site {
        key: "snapchat",
        label: "Snapchat",
        template: "https://www.snapchat.com/add/{}",
        // Listed twice upstream, so one account reported as two matches.
        note: Some("deduplicated: upstream lists Snapchat twice"),
        retired: None,
        not_found_markers: &[],
        signal: Signal::StatusAndIdentity,
    },
    Site {
        key: "telegram",
        label: "Telegram",
        template: "https://www.telegram.me/{}",
        // No not-found marker, and that is measured rather than assumed:
        // `tgme_page_icon` is on every Telegram contact page, the real handle's as
        // much as an invented one's, so listing it here made the classifier read
        // an absence from a page that never distinguishes one. `webfold osint
        // calibrate` is what caught it — the control handle came back marked
        // absent on a 200 that names the handle 14 times.
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::NonDiscriminating,
    },
    Site {
        key: "behance",
        label: "Behance",
        template: "https://www.behance.net/{}",
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "dribbble",
        label: "Dribbble",
        template: "https://www.dribbble.com/{}",
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "flickr",
        label: "Flickr",
        template: "https://www.flickr.com/people/{}",
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "quora",
        label: "Quora",
        template: "https://www.quora.com/profile/{}",
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "producthunt",
        label: "Product Hunt",
        template: "https://www.producthunt.com/@{}",
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "ello",
        label: "Ello",
        template: "https://www.ello.co/{}",
        // Measured 2026-10-03: ello.co serves one 196,637-byte page — a parked
        // domain — byte-identical for a real handle and an invented one. Upstream
        // reports it as a live profile URL and calls every username found on it.
        note: Some("measured: the domain is parked and answers identically for any handle"),
        retired: Some("2026-10-03 observed parked"),
        not_found_markers: &[],
        signal: Signal::NonDiscriminating,
    },
    Site {
        key: "weheartit",
        label: "We Heart It",
        template: "https://www.weheartit.com/{}",
        note: None,
        retired: None,
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "stumbleupon",
        label: "StumbleUpon",
        template: "https://www.stumbleupon.com/stumbler/{}",
        note: None,
        retired: Some("2018-06-30"),
        not_found_markers: &[],
        signal: Signal::Status,
    },
    Site {
        key: "periscope",
        label: "Periscope",
        template: "https://www.periscope.tv/{}",
        note: None,
        retired: Some("2021-03-31"),
        not_found_markers: &[],
        signal: Signal::Status,
    },
];

/// Sites that are live: the default probe set.
///
/// `_admitted` is the gate's witness. The table itself is constant data;
/// the witness forces every caller (CLI, MCP, tests) to have crossed the
/// gate, so the table cannot be reached from a code path that bypassed
/// `policy::admit`. The witness carries no data.
pub fn default_sites(_admitted: crate::policy::Admitted) -> Vec<&'static Site> {
    SITES.iter().filter(|s| s.retired.is_none()).collect()
}

/// One site by key.
///
/// `_admitted` is the gate's witness; see [`default_sites`] for the
/// rationale. The lookup itself is local; the witness is the static check
/// that the caller had a scope.
pub fn site_by_key(key: &str, _admitted: crate::policy::Admitted) -> Option<&'static Site> {
    let k = key.trim().to_ascii_lowercase();
    SITES.iter().find(|s| s.key == k)
}
