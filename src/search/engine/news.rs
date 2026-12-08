//! The News tab: the news verticals of the general engines, and the publishers
//! that are searched directly.
//!
//! What it is: engines that answer a question about recent events rather than
//! about the whole web.
//!
//! What it guarantees: every engine here is either a vertical of an engine in
//! the General tab — and therefore speaks for the same index family, which the
//! consensus counts once — or a publisher with its own index.

use super::{Capabilities, EngineSpec, EngineTab, UrlTemplate};

/// The news verticals of the general engines.
pub fn news_verticals() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "bing-news",
            EngineTab::News,
            &["bing"],
            UrlTemplate::with("https://www.bing.com/news/search?q=", "&FORM=HDRSC6"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Bing))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Bing)),
        EngineSpec::serp(
            "duckduckgo-news",
            EngineTab::News,
            &["bing"],
            UrlTemplate::with("https://html.duckduckgo.com/html/?q=", "&iar=news"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::DuckDuckGo))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::DuckDuckGo)),
        EngineSpec::serp(
            "google-news",
            EngineTab::News,
            &["google"],
            UrlTemplate::with("https://www.google.com/search?q=", "&tbm=nws&num=20"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                time_range: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Google))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Google)),
        EngineSpec::serp(
            "brave-news",
            EngineTab::News,
            &["brave"],
            UrlTemplate::with("https://search.brave.com/search?q=", "&source=news"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Brave))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Brave)),
        EngineSpec::serp(
            "qwant-news",
            EngineTab::News,
            &["google"],
            UrlTemplate::with("https://www.qwant.com/?q=", "&t=news"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Qwant))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Qwant)),
        EngineSpec::serp(
            "fireball-news",
            EngineTab::News,
            &["fireball"],
            UrlTemplate::with("https://fireball.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "tusksearch-news",
            EngineTab::News,
            &["tusksearch"],
            UrlTemplate::with("https://tusksearch.com/search?q=", ""),
            Capabilities::default(),
        ),
    ]
}

/// The publishers and collections, searched directly.
pub fn publishers() -> Vec<EngineSpec> {
    vec![
        EngineSpec::json(
            "wikinews",
            EngineTab::News,
            &["wikimedia"],
            UrlTemplate::with(
                "https://en.wikinews.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "reuters",
            EngineTab::News,
            &["reuters"],
            UrlTemplate::with("https://www.reuters.com/site-search/?query=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "tagesschau",
            EngineTab::News,
            &["tagesschau"],
            UrlTemplate::with("https://www.tagesschau.de/suche2?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "ansa",
            EngineTab::News,
            &["ansa"],
            UrlTemplate::with("https://www.ansa.it/ricerca?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "ilpost",
            EngineTab::News,
            &["ilpost"],
            UrlTemplate::with("https://www.ilpost.it/ricerca?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "naver-news",
            EngineTab::News,
            &["naver"],
            UrlTemplate::with(
                "https://search.naver.com/search.naver?query=",
                "&where=news",
            ),
            Capabilities {
                pagination: true,
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "sogou-wechat",
            EngineTab::News,
            &["sogou"],
            UrlTemplate::with("https://weixin.sogou.com/weixin?type=2&query=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
    ]
}

/// Every engine of the News tab.
pub fn all() -> Vec<EngineSpec> {
    let mut engines = news_verticals();
    engines.extend(publishers());
    engines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::engine::EngineTab;

    #[test]
    fn a_news_vertical_speaks_for_the_same_family_as_its_parent() {
        // The parent engine lives in the General tab, so the comparison is
        // against the whole registry, not this tab alone.
        let mut engines = all();
        engines.extend(crate::search::engine::general::all());
        let family_of = |name: &str| {
            engines
                .iter()
                .find(|e| e.name == name)
                .map(|e| e.family())
                .unwrap()
        };
        assert_eq!(family_of("bing-news"), family_of("bing"));
        assert_eq!(family_of("duckduckgo-news"), family_of("duckduckgo"));
        assert_eq!(family_of("google-news"), family_of("google"));
    }

    #[test]
    fn every_news_engine_is_on_the_news_tab() {
        for engine in all() {
            assert_eq!(engine.tab, EngineTab::News);
        }
    }
}
