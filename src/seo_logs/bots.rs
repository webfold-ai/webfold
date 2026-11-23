//! User-agent classification for access-log requests.
//!
//! Each rule is a case-insensitive substring of the user agent. The first matching rule wins, so
//! the more specific tokens (`googlebot-image`, `applebot-extended`) come before the general ones.
//! A user agent that matches no rule but carries a generic robot token (`bot`, `crawl`, `spider`,
//! `curl/`, and similar) is an other bot; everything else is people.

/// The class of a request's client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    Search,
    Ai,
    SeoTool,
    OtherBot,
    Human,
}

impl Class {
    /// Every class, in report order.
    pub const ALL: [Class; 5] = [
        Class::Search,
        Class::Ai,
        Class::SeoTool,
        Class::OtherBot,
        Class::Human,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Class::Search => "search engine",
            Class::Ai => "AI crawler",
            Class::SeoTool => "SEO tool",
            Class::OtherBot => "other bot",
            Class::Human => "people",
        }
    }

    /// True for every class except people.
    pub fn is_crawler(self) -> bool {
        self != Class::Human
    }
}

/// What a user agent claims to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub class: Class,
    /// Canonical crawler name, such as `Googlebot-Image`.
    pub name: &'static str,
}

struct Rule {
    needle: &'static str,
    class: Class,
    name: &'static str,
}

/// Ordered: the first match wins.
const RULES: &[Rule] = &[
    Rule {
        needle: "googlebot-image",
        class: Class::Search,
        name: "Googlebot-Image",
    },
    Rule {
        needle: "googlebot-news",
        class: Class::Search,
        name: "Googlebot-News",
    },
    Rule {
        needle: "googlebot-video",
        class: Class::Search,
        name: "Googlebot-Video",
    },
    Rule {
        needle: "googlebot",
        class: Class::Search,
        name: "Googlebot",
    },
    Rule {
        needle: "google-inspectiontool",
        class: Class::Search,
        name: "Google-InspectionTool",
    },
    Rule {
        needle: "google-extended",
        class: Class::Ai,
        name: "Google-Extended",
    },
    Rule {
        needle: "googleother",
        class: Class::OtherBot,
        name: "GoogleOther",
    },
    Rule {
        needle: "adsbot-google",
        class: Class::OtherBot,
        name: "AdsBot-Google",
    },
    Rule {
        needle: "mediapartners-google",
        class: Class::OtherBot,
        name: "Mediapartners-Google",
    },
    Rule {
        needle: "storebot-google",
        class: Class::OtherBot,
        name: "Storebot-Google",
    },
    Rule {
        needle: "apis-google",
        class: Class::OtherBot,
        name: "APIs-Google",
    },
    Rule {
        needle: "bingbot",
        class: Class::Search,
        name: "Bingbot",
    },
    Rule {
        needle: "bingpreview",
        class: Class::Search,
        name: "BingPreview",
    },
    Rule {
        needle: "yandexbot",
        class: Class::Search,
        name: "YandexBot",
    },
    Rule {
        needle: "baiduspider",
        class: Class::Search,
        name: "Baiduspider",
    },
    Rule {
        needle: "duckduckbot",
        class: Class::Search,
        name: "DuckDuckBot",
    },
    Rule {
        needle: "applebot-extended",
        class: Class::Ai,
        name: "Applebot-Extended",
    },
    Rule {
        needle: "applebot",
        class: Class::Search,
        name: "Applebot",
    },
    Rule {
        needle: "slurp",
        class: Class::Search,
        name: "Yahoo Slurp",
    },
    Rule {
        needle: "sogou",
        class: Class::Search,
        name: "Sogou",
    },
    Rule {
        needle: "petalbot",
        class: Class::Search,
        name: "PetalBot",
    },
    Rule {
        needle: "gptbot",
        class: Class::Ai,
        name: "GPTBot",
    },
    Rule {
        needle: "oai-searchbot",
        class: Class::Ai,
        name: "OAI-SearchBot",
    },
    Rule {
        needle: "chatgpt-user",
        class: Class::Ai,
        name: "ChatGPT-User",
    },
    Rule {
        needle: "claude-searchbot",
        class: Class::Ai,
        name: "Claude-SearchBot",
    },
    Rule {
        needle: "claude-user",
        class: Class::Ai,
        name: "Claude-User",
    },
    Rule {
        needle: "claudebot",
        class: Class::Ai,
        name: "ClaudeBot",
    },
    Rule {
        needle: "anthropic-ai",
        class: Class::Ai,
        name: "anthropic-ai",
    },
    Rule {
        needle: "perplexity-user",
        class: Class::Ai,
        name: "Perplexity-User",
    },
    Rule {
        needle: "perplexitybot",
        class: Class::Ai,
        name: "PerplexityBot",
    },
    Rule {
        needle: "ccbot",
        class: Class::Ai,
        name: "CCBot",
    },
    Rule {
        needle: "bytespider",
        class: Class::Ai,
        name: "Bytespider",
    },
    Rule {
        needle: "amazonbot",
        class: Class::Ai,
        name: "Amazonbot",
    },
    Rule {
        needle: "meta-externalagent",
        class: Class::Ai,
        name: "meta-externalagent",
    },
    Rule {
        needle: "meta-externalfetcher",
        class: Class::Ai,
        name: "meta-externalfetcher",
    },
    Rule {
        needle: "cohere-ai",
        class: Class::Ai,
        name: "cohere-ai",
    },
    Rule {
        needle: "diffbot",
        class: Class::Ai,
        name: "Diffbot",
    },
    Rule {
        needle: "imagesiftbot",
        class: Class::Ai,
        name: "ImagesiftBot",
    },
    Rule {
        needle: "ahrefsbot",
        class: Class::SeoTool,
        name: "AhrefsBot",
    },
    Rule {
        needle: "semrushbot",
        class: Class::SeoTool,
        name: "SemrushBot",
    },
    Rule {
        needle: "mj12bot",
        class: Class::SeoTool,
        name: "MJ12bot",
    },
    Rule {
        needle: "dotbot",
        class: Class::SeoTool,
        name: "DotBot",
    },
    Rule {
        needle: "screaming frog",
        class: Class::SeoTool,
        name: "Screaming Frog SEO Spider",
    },
    Rule {
        needle: "rogerbot",
        class: Class::SeoTool,
        name: "rogerbot",
    },
    Rule {
        needle: "dataforseobot",
        class: Class::SeoTool,
        name: "DataForSeoBot",
    },
    Rule {
        needle: "serpstatbot",
        class: Class::SeoTool,
        name: "serpstatbot",
    },
];

/// Tokens that mark an unlisted client as an other bot or script rather than a person.
const GENERIC_BOT_TOKENS: &[&str] = &[
    "bot",
    "crawl",
    "spider",
    "scrape",
    "scraper",
    "monitor",
    "uptime",
    "curl/",
    "wget/",
    "python-requests",
    "python-urllib",
    "go-http-client",
    "libwww",
    "okhttp",
    "java/",
    "httpclient",
    "headlesschrome",
    "phantomjs",
];

/// Classify a user agent. An empty or `-` user agent is an other bot, not a person.
pub fn classify(user_agent: &str) -> Identity {
    let ua = user_agent.trim();
    if ua.is_empty() || ua == "-" {
        return Identity {
            class: Class::OtherBot,
            name: "(no user agent)",
        };
    }
    let lower = ua.to_ascii_lowercase();
    if let Some(rule) = RULES.iter().find(|rule| lower.contains(rule.needle)) {
        return Identity {
            class: rule.class,
            name: rule.name,
        };
    }
    if GENERIC_BOT_TOKENS.iter().any(|token| lower.contains(token)) {
        return Identity {
            class: Class::OtherBot,
            name: "(unidentified bot)",
        };
    }
    Identity {
        class: Class::Human,
        name: "people",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_crawlers_and_their_variants_are_classified() {
        let g =
            classify("Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)");
        assert_eq!((g.class, g.name), (Class::Search, "Googlebot"));
        let img = classify("Googlebot-Image/1.0");
        assert_eq!(img.name, "Googlebot-Image");
        assert_eq!(
            classify("Mozilla/5.0 (compatible; bingbot/2.0)").name,
            "Bingbot"
        );
        assert_eq!(
            classify("Mozilla/5.0 (compatible; YandexBot/3.0)").class,
            Class::Search
        );
        assert_eq!(
            classify("Mozilla/5.0 (compatible; Baiduspider/2.0)").class,
            Class::Search
        );
        assert_eq!(classify("DuckDuckBot/1.1").class, Class::Search);
        assert_eq!(
            classify("Mozilla/5.0 (Macintosh) Applebot/0.1").class,
            Class::Search
        );
    }

    #[test]
    fn ai_crawlers_are_separate_from_search_including_google_extended() {
        assert_eq!(
            classify("Mozilla/5.0; compatible; GPTBot/1.2").class,
            Class::Ai
        );
        assert_eq!(classify("OAI-SearchBot/1.0").class, Class::Ai);
        assert_eq!(
            classify("Mozilla/5.0 AppleWebKit; compatible; ChatGPT-User/1.0").name,
            "ChatGPT-User"
        );
        assert_eq!(classify("ClaudeBot/1.0").class, Class::Ai);
        assert_eq!(classify("Claude-User/1.0").name, "Claude-User");
        assert_eq!(classify("PerplexityBot/1.0").class, Class::Ai);
        assert_eq!(
            classify("Mozilla/5.0; Google-Extended").name,
            "Google-Extended"
        );
        assert_eq!(classify("Mozilla/5.0; Google-Extended").class, Class::Ai);
        assert_eq!(classify("CCBot/2.0").class, Class::Ai);
        assert_eq!(classify("Bytespider").class, Class::Ai);
        assert_eq!(classify("Amazonbot/0.1").class, Class::Ai);
        assert_eq!(classify("meta-externalagent/1.1").class, Class::Ai);
        assert_eq!(classify("Applebot-Extended/0.1").class, Class::Ai);
    }

    #[test]
    fn seo_tools_and_generic_bots_are_other_classes() {
        assert_eq!(
            classify("Mozilla/5.0 (compatible; AhrefsBot/7.0)").class,
            Class::SeoTool
        );
        assert_eq!(classify("SemrushBot/7~bl").class, Class::SeoTool);
        assert_eq!(classify("MJ12bot/v1.4.8").class, Class::SeoTool);
        assert_eq!(classify("DotBot/1.2").class, Class::SeoTool);
        assert_eq!(
            classify("Screaming Frog SEO Spider/19.0").class,
            Class::SeoTool
        );
        assert_eq!(classify("curl/8.0.1").class, Class::OtherBot);
        assert_eq!(classify("python-requests/2.31").class, Class::OtherBot);
        assert_eq!(classify("SomeRandomBot/1.0").class, Class::OtherBot);
        assert_eq!(
            classify("AdsBot-Google (+http://www.google.com/adsbot.html)").class,
            Class::OtherBot
        );
        assert_eq!(classify("").class, Class::OtherBot);
        assert_eq!(classify("-").name, "(no user agent)");
    }

    #[test]
    fn browsers_are_people() {
        let chrome = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
        assert_eq!(classify(chrome).class, Class::Human);
        assert_eq!(classify(chrome).name, "people");
        assert!(!Class::Human.is_crawler());
        assert!(Class::Search.is_crawler());
    }

    #[test]
    fn every_rule_has_a_name_and_a_needle_that_is_lowercase() {
        for rule in RULES {
            assert_eq!(
                rule.needle,
                rule.needle.to_ascii_lowercase(),
                "{}",
                rule.needle
            );
            assert!(!rule.name.is_empty());
        }
    }
}
