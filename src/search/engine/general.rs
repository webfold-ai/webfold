//! The General tab: the main web engines, the other web engines, the regional
//! ones, and the reference and translation services.
//!
//! What it is: the engines that answer an ordinary question about the open
//! web, plus the reference sources a question about a topic usually wants.
//!
//! What it guarantees: every engine here answers without a credential, and
//! every engine declares whether it paginates, localises, honours safe search
//! or takes a time range, so the caller never asks for a capability the engine
//! does not have.
//!
//! What it deliberately does not do: it does not assert that any of these
//! engines answers from any particular host. Reachability is a runtime
//! measurement, not a property of this table.

use super::{Capabilities, EngineSpec, EngineTab, UrlTemplate};

/// The main web engines: the ones with their own index.
pub fn main_web_engines() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "bing",
            EngineTab::General,
            &["bing"],
            UrlTemplate::with("https://www.bing.com/search?q=", "&count=20"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                time_range: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Bing)),
        EngineSpec::serp(
            "duckduckgo",
            EngineTab::General,
            &["bing"],
            UrlTemplate::with("https://html.duckduckgo.com/html/?q=", "&kl=wt-wt"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                results_per_page: 10,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::DuckDuckGo)),
        EngineSpec::serp(
            "google",
            EngineTab::General,
            &["google"],
            UrlTemplate::with("https://www.google.com/search?q=", "&num=20"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                time_range: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Google)),
        EngineSpec::serp(
            "brave",
            EngineTab::General,
            &["brave"],
            UrlTemplate::with("https://search.brave.com/search?q=", "&offset=0"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Brave)),
        EngineSpec::serp(
            "qwant",
            EngineTab::General,
            &["google"],
            UrlTemplate::with("https://www.qwant.com/?q=", "&t=web"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                results_per_page: 10,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Qwant)),
        EngineSpec::serp(
            "yahoo",
            EngineTab::General,
            &["bing"],
            UrlTemplate::with("https://search.yahoo.com/search?p=", "&n=20"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Yahoo)),
        EngineSpec::serp(
            "yandex",
            EngineTab::General,
            &["yandex"],
            UrlTemplate::with("https://yandex.com/search/?text=", "&lr=87"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Yandex)),
        EngineSpec::serp(
            "ecosia",
            EngineTab::General,
            &["google"],
            UrlTemplate::with("https://www.ecosia.org/search?q=", "&addon=opensearch"),
            Capabilities {
                locale: true,
                safe_search: true,
                results_per_page: 10,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Ecosia)),
        EngineSpec::serp(
            "seznam",
            EngineTab::General,
            &["seznam"],
            UrlTemplate::with("https://search.seznam.cz/?q=", "&count=20"),
            Capabilities {
                pagination: true,
                locale: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Seznam)),
        EngineSpec::serp(
            "naver",
            EngineTab::General,
            &["naver"],
            UrlTemplate::with("https://search.naver.com/search.naver?query=", "&where=web"),
            Capabilities {
                pagination: true,
                locale: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Naver)),
        EngineSpec::serp(
            "google-cse",
            EngineTab::General,
            &["google"],
            UrlTemplate::with("https://www.google.com/cse?cx=", "&q="),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
    ]
}

/// The other web engines and discovery services.
pub fn other_web_engines() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "fastbot",
            EngineTab::General,
            &["fastbot"],
            UrlTemplate::with("https://fastbot.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "fireball",
            EngineTab::General,
            &["fireball"],
            UrlTemplate::with("https://fireball.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "gigablast",
            EngineTab::General,
            &["gigablast"],
            UrlTemplate::with("https://www.gigablast.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mwmbl",
            EngineTab::General,
            &["mwmbl"],
            UrlTemplate::with("https://mwmbl.org/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mojeek",
            EngineTab::General,
            &["mojeek"],
            UrlTemplate::with("https://www.mojeek.com/search?q=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Mojeek)),
        EngineSpec::serp(
            "presearch",
            EngineTab::General,
            &["presearch"],
            UrlTemplate::with("https://presearch.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "rightdao",
            EngineTab::General,
            &["rightdao"],
            UrlTemplate::with("https://rightdao.com/search?query=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "seekr",
            EngineTab::General,
            &["seekr"],
            UrlTemplate::with("https://seekr.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "startpage",
            EngineTab::General,
            &["google"],
            UrlTemplate::with("https://www.startpage.com/sp/search?query=", ""),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Startpage)),
        EngineSpec::serp(
            "marginalia",
            EngineTab::General,
            &["marginalia"],
            UrlTemplate::with("https://search.marginalia.nu/search?query=", ""),
            Capabilities {
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Marginalia)),
        EngineSpec::serp(
            "yep",
            EngineTab::General,
            &["yep"],
            UrlTemplate::with("https://yep.com/web?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "gabanza",
            EngineTab::General,
            &["gabanza"],
            UrlTemplate::with("https://gabanza.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "boardreader",
            EngineTab::General,
            &["boardreader"],
            UrlTemplate::with("https://boardreader.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "crowdview",
            EngineTab::General,
            &["crowdview"],
            UrlTemplate::with("https://crowdview.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "encyclosearch",
            EngineTab::General,
            &["encyclosearch"],
            UrlTemplate::with("https://encyclosearch.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "fynd",
            EngineTab::General,
            &["fynd"],
            UrlTemplate::with("https://fynd.io/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "gmsearch",
            EngineTab::General,
            &["gmsearch"],
            UrlTemplate::with("https://search.gmx.com/web?query=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "privacyswall",
            EngineTab::General,
            &["privacyswall"],
            UrlTemplate::with("https://search.privacyswall.org/search/secure/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "result-hunter",
            EngineTab::General,
            &["result-hunter"],
            UrlTemplate::with("https://result-hunter.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "tusksearch",
            EngineTab::General,
            &["tusksearch"],
            UrlTemplate::with("https://tusksearch.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "vuhuv",
            EngineTab::General,
            &["vuhuv"],
            UrlTemplate::with("https://vuhuv.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "yacy",
            EngineTab::General,
            &["yacy"],
            UrlTemplate::with("https://yacy.net/?query=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "zapmeta",
            EngineTab::General,
            &["zapmeta"],
            UrlTemplate::with("https://search.zapmeta.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "duckduckgo-definitions",
            EngineTab::General,
            &["bing"],
            UrlTemplate::with("https://html.duckduckgo.com/html/?q=", "&df=def"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "duckduckgo-web",
            EngineTab::General,
            &["bing"],
            UrlTemplate::with("https://html.duckduckgo.com/html/?q=", "&kp=-2"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "searchmysite",
            EngineTab::General,
            &["searchmysite"],
            UrlTemplate::with("https://searchmysite.net/search/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "wiby",
            EngineTab::General,
            &["wiby"],
            UrlTemplate::with("https://wiby.me/?q=", ""),
            Capabilities::default(),
        ),
    ]
}

/// The regional and language-specific web engines.
pub fn regional_web_engines() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "search-ch",
            EngineTab::General,
            &["swisscows"],
            UrlTemplate::with("https://swisscows.com/en/web?query=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "bpb",
            EngineTab::General,
            &["bpb"],
            UrlTemplate::with("https://www.bpb.de/suche?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "reloado",
            EngineTab::General,
            &["reloado"],
            UrlTemplate::with("https://reloado.de/suche?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "wikimini",
            EngineTab::General,
            &["wikimini"],
            UrlTemplate::with("https://wikimini.org/w/index.php?search=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "abc-nyheter",
            EngineTab::General,
            &["abc"],
            UrlTemplate::with("https://www.abc.no/sok/?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "360search",
            EngineTab::General,
            &["360"],
            UrlTemplate::with("https://www.so.com/s?q=", ""),
            Capabilities {
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "baidu",
            EngineTab::General,
            &["baidu"],
            UrlTemplate::with("https://www.baidu.com/s?wd=", "&rn=20"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Baidu)),
        EngineSpec::serp(
            "quark",
            EngineTab::General,
            &["quark"],
            UrlTemplate::with("https://quark.sm.cn/s?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "sogou",
            EngineTab::General,
            &["sogou"],
            UrlTemplate::with("https://www.sogou.com/web?query=", ""),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        ),
    ]
}

/// The reference, book and translation services.
pub fn reference_engines() -> Vec<EngineSpec> {
    vec![
        EngineSpec::json(
            "openlibrary",
            EngineTab::General,
            &["openlibrary"],
            UrlTemplate::with("https://openlibrary.org/search.json?q=", "&limit=20"),
            super::JsonShape::Docs,
            Capabilities {
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "wikipedia",
            EngineTab::General,
            &["wikipedia"],
            UrlTemplate::with(
                "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities {
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Api),
        EngineSpec::json(
            "wikibooks",
            EngineTab::General,
            &["wikimedia"],
            UrlTemplate::with(
                "https://en.wikibooks.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "wikiquote",
            EngineTab::General,
            &["wikimedia"],
            UrlTemplate::with(
                "https://en.wikiquote.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "wikisource",
            EngineTab::General,
            &["wikimedia"],
            UrlTemplate::with(
                "https://en.wikisource.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "wikiversity",
            EngineTab::General,
            &["wikimedia"],
            UrlTemplate::with(
                "https://en.wikiversity.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "wikivoyage",
            EngineTab::General,
            &["wikimedia"],
            UrlTemplate::with(
                "https://en.wikivoyage.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "wikidata",
            EngineTab::General,
            &["wikidata"],
            UrlTemplate::with(
                "https://www.wikidata.org/w/api.php?action=wbsearchentities&search=",
                "&language=en&format=json&limit=20",
            ),
            super::JsonShape::Items,
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "dictzone",
            EngineTab::General,
            &["dictzone"],
            UrlTemplate::with("https://www.dictzone.com/dictionary?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "lingva",
            EngineTab::General,
            &["lingva"],
            UrlTemplate::with("https://lingva.ml/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mozhi",
            EngineTab::General,
            &["mozhi"],
            UrlTemplate::with("https://mozhi.xyz/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mymemory-translated",
            EngineTab::General,
            &["mymemory"],
            UrlTemplate::with("https://mymemory.translated.net/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "currency-converter",
            EngineTab::General,
            &["currency"],
            UrlTemplate::with(
                "https://www.xe.com/currencyconverter/?from=USD&to=EUR&q=",
                "",
            ),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "tineye",
            EngineTab::General,
            &["tineye"],
            UrlTemplate::with("https://tineye.com/search?url=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "wolframalpha",
            EngineTab::General,
            &["wolfram"],
            UrlTemplate::with("https://www.wolframalpha.com/input/?i=", ""),
            Capabilities::default(),
        ),
    ]
}

/// Every engine of the General tab.
pub fn all() -> Vec<EngineSpec> {
    let mut engines = main_web_engines();
    engines.extend(other_web_engines());
    engines.extend(regional_web_engines());
    engines.extend(reference_engines());
    engines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::engine::{EngineTab, UrlTemplate};

    #[test]
    fn every_general_engine_answers_without_a_credential() {
        for engine in all() {
            assert!(
                !engine.capabilities.token_required,
                "{} needs a token",
                engine.name
            );
            assert_eq!(engine.tab, EngineTab::General);
        }
    }

    #[test]
    fn the_verticals_of_one_engine_share_one_index_family() {
        let engines = all();
        let family_of = |name: &str| {
            engines
                .iter()
                .find(|e| e.name == name)
                .map(|e| e.family())
                .unwrap()
        };
        // DuckDuckGo and Yahoo both serve the Bing index; Ecosia and Qwant both
        // serve Google's. The consensus counts families, so these must agree.
        assert_eq!(family_of("duckduckgo"), family_of("yahoo"));
        assert_eq!(family_of("ecosia"), family_of("qwant"));
        assert_ne!(family_of("bing"), family_of("google"));
    }

    #[test]
    fn a_general_engine_builds_a_url_from_its_template() {
        let engines = all();
        let bing = engines.iter().find(|e| e.name == "bing").unwrap();
        assert_eq!(
            bing.url.build("webfold h2h"),
            "https://www.bing.com/search?q=webfold+h2h&count=20"
        );
        assert_eq!(
            UrlTemplate::new("https://x.test/?q=").build("a b"),
            "https://x.test/?q=a+b"
        );
    }
}
