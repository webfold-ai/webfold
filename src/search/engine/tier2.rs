//! The second tier of tabs: videos, maps, music, science, files and social.
//!
//! What it is: the rest of the scope, declared in full and built after the
//! first tier. The scope document fixes the order — General, News,
//! IT/software/code and Images first — and this file is everything after
//! that.
//!
//! What it guarantees: the same registry contract as the first tier. An
//! engine here is a registry entry with a request builder, a parser, a
//! capability declaration and a configuration section, and it answers without
//! a credential.
//!
//! What it deliberately does not do: it does not claim that any of these
//! engines is reachable from any particular host. The tables are the scope;
//! reachability is measured at runtime.

use super::{Capabilities, EngineSpec, EngineTab, UrlTemplate};

/// The Videos tab.
pub fn videos() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "bing-videos",
            EngineTab::Videos,
            &["bing"],
            UrlTemplate::with("https://www.bing.com/videos/search?q=", "&count=35"),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                results_per_page: 35,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Bing))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Bing)),
        EngineSpec::serp(
            "duckduckgo-videos",
            EngineTab::Videos,
            &["bing"],
            UrlTemplate::with(
                "https://html.duckduckgo.com/html/?q=",
                "&iax=videos&ia=videos",
            ),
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
            "google-videos",
            EngineTab::Videos,
            &["google"],
            UrlTemplate::with("https://www.google.com/search?q=", "&tbm=vid&num=20"),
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
            "brave-videos",
            EngineTab::Videos,
            &["brave"],
            UrlTemplate::with("https://search.brave.com/videos?q=", ""),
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
            "qwant-videos",
            EngineTab::Videos,
            &["google"],
            UrlTemplate::with("https://www.qwant.com/?q=", "&t=videos"),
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
            "yandex-videos",
            EngineTab::Videos,
            &["yandex"],
            UrlTemplate::with("https://yandex.com/video/search?text=", ""),
            Capabilities {
                pagination: true,
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Yandex))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Yandex)),
        EngineSpec::serp(
            "360search-videos",
            EngineTab::Videos,
            &["360"],
            UrlTemplate::with("https://www.so.com/s?q=", "&src=video"),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "fireball-videos",
            EngineTab::Videos,
            &["fireball"],
            UrlTemplate::with("https://fireball.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "privacyswall-videos",
            EngineTab::Videos,
            &["privacyswall"],
            UrlTemplate::with(
                "https://search.privacyswall.org/search/secure/videos/?q=",
                "",
            ),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "tusksearch-videos",
            EngineTab::Videos,
            &["tusksearch"],
            UrlTemplate::with("https://tusksearch.com/search/videos?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "vuhuv-videos",
            EngineTab::Videos,
            &["vuhuv"],
            UrlTemplate::with("https://vuhuv.com/videos?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "bilibili",
            EngineTab::Videos,
            &["bilibili"],
            UrlTemplate::with("https://search.bilibili.com/all?keyword=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "bitchute",
            EngineTab::Videos,
            &["bitchute"],
            UrlTemplate::with("https://www.bitchute.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "dailymotion",
            EngineTab::Videos,
            &["dailymotion"],
            UrlTemplate::with("https://www.dailymotion.com/search/", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "findfiles-videos",
            EngineTab::Videos,
            &["findfiles"],
            UrlTemplate::with("https://www.findfiles.com/search/videos?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "google-play-movies",
            EngineTab::Videos,
            &["google"],
            UrlTemplate::with("https://play.google.com/store/movies?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "media-ccc-de",
            EngineTab::Videos,
            &["ccc"],
            UrlTemplate::with("https://media.ccc.de/search?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "odysee",
            EngineTab::Videos,
            &["odysee"],
            UrlTemplate::with("https://odysee.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "peertube",
            EngineTab::Videos,
            &["peertube"],
            UrlTemplate::with("https://sepiasearch.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "pixabay-videos",
            EngineTab::Videos,
            &["pixabay"],
            UrlTemplate::with("https://pixabay.com/videos/search/", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "rumble",
            EngineTab::Videos,
            &["rumble"],
            UrlTemplate::with("https://rumble.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "sepia-search",
            EngineTab::Videos,
            &["sepia"],
            UrlTemplate::with("https://sepia-search.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "vimeo",
            EngineTab::Videos,
            &["vimeo"],
            UrlTemplate::with("https://vimeo.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "wikimedia-commons-videos",
            EngineTab::Videos,
            &["wikimedia"],
            UrlTemplate::with("https://commons.wikimedia.org/w/index.php?search=", "&ns=6"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "youtube",
            EngineTab::Videos,
            &["youtube"],
            UrlTemplate::with("https://www.youtube.com/results?search_query=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "mediathekviewweb",
            EngineTab::Videos,
            &["mediathekviewweb"],
            UrlTemplate::with("https://www.mediathekviewweb.de/suche?query=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "ina",
            EngineTab::Videos,
            &["ina"],
            UrlTemplate::with("https://www.ina.fr/recherche?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "niconico",
            EngineTab::Videos,
            &["niconico"],
            UrlTemplate::with("https://www.nicovideo.jp/search?keyword=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "naver-videos",
            EngineTab::Videos,
            &["naver"],
            UrlTemplate::with(
                "https://search.naver.com/search.naver?query=",
                "&where=video",
            ),
            Capabilities {
                pagination: true,
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "acfun",
            EngineTab::Videos,
            &["acfun"],
            UrlTemplate::with("https://search.acfun.cn/search?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "iqiyi",
            EngineTab::Videos,
            &["iqiyi"],
            UrlTemplate::with("https://www.iqiyi.com/search/", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "sogou-videos",
            EngineTab::Videos,
            &["sogou"],
            UrlTemplate::with("https://video.sogou.com/videolist?query=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
    ]
}

/// The Maps and location tab.
pub fn maps() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "apple-maps",
            EngineTab::Maps,
            &["apple"],
            UrlTemplate::with("https://maps.apple.com/?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "openstreetmap",
            EngineTab::Maps,
            &["osm"],
            UrlTemplate::with("https://www.openstreetmap.org/search?query=", ""),
            Capabilities::default(),
        ),
        EngineSpec::json(
            "photon",
            EngineTab::Maps,
            &["osm"],
            UrlTemplate::with("https://photon.komoot.io/api/?q=", "&limit=20"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
    ]
}

/// The Music and audio tab.
pub fn music() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "genius",
            EngineTab::Music,
            &["genius"],
            UrlTemplate::with("https://genius.com/search?q=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "radio-browser",
            EngineTab::Music,
            &["radio-browser"],
            UrlTemplate::with(
                "https://de1.api.radio-browser.info/json/stations/search?name=",
                "&limit=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "bandcamp",
            EngineTab::Music,
            &["bandcamp"],
            UrlTemplate::with("https://bandcamp.com/search?q=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "deezer",
            EngineTab::Music,
            &["deezer"],
            UrlTemplate::with("https://api.deezer.com/search?q=", "&limit=25"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 25,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "findfiles-music",
            EngineTab::Music,
            &["findfiles"],
            UrlTemplate::with("https://www.findfiles.com/search/music?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mixcloud",
            EngineTab::Music,
            &["mixcloud"],
            UrlTemplate::with("https://www.mixcloud.com/discover/", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "soundcloud",
            EngineTab::Music,
            &["soundcloud"],
            UrlTemplate::with("https://soundcloud.com/search?q=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "wikimedia-commons-audio",
            EngineTab::Music,
            &["wikimedia"],
            UrlTemplate::with("https://commons.wikimedia.org/w/index.php?search=", "&ns=6"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "yandex-music",
            EngineTab::Music,
            &["yandex"],
            UrlTemplate::with("https://music.yandex.ru/search?text=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Yandex))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Yandex)),
        EngineSpec::serp(
            "youtube-music",
            EngineTab::Music,
            &["youtube"],
            UrlTemplate::with("https://music.youtube.com/search?q=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
    ]
}

/// The Science and research tab.
pub fn science() -> Vec<EngineSpec> {
    vec![
        EngineSpec::json(
            "arxiv",
            EngineTab::Science,
            &["arxiv"],
            UrlTemplate::with(
                "https://export.arxiv.org/api/query?search_query=all:",
                "&max_results=20",
            ),
            super::JsonShape::Atom,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Api)
        .with_parser(super::EngineParser::Api),
        EngineSpec::json(
            "crossref",
            EngineTab::Science,
            &["crossref"],
            UrlTemplate::with("https://api.crossref.org/works?query=", "&rows=20"),
            super::JsonShape::MessageItems,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Api)
        .with_parser(super::EngineParser::Api),
        EngineSpec::json(
            "openalex",
            EngineTab::Science,
            &["openalex"],
            UrlTemplate::with("https://api.openalex.org/works?search=", "&per-page=20"),
            super::JsonShape::Results,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Api)
        .with_parser(super::EngineParser::Api),
        EngineSpec::json(
            "pubmed",
            EngineTab::Science,
            &["pubmed"],
            UrlTemplate::with(
                "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&term=",
                "&retmax=20&retmode=json",
            ),
            super::JsonShape::Results,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "europe-pmc",
            EngineTab::Science,
            &["europepmc"],
            UrlTemplate::with(
                "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query=",
                "&pageSize=20&format=json",
            ),
            super::JsonShape::Results,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "google-scholar",
            EngineTab::Science,
            &["google"],
            UrlTemplate::with("https://scholar.google.com/scholar?q=", ""),
            Capabilities {
                pagination: true,
                safe_search: true,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "semantic-scholar",
            EngineTab::Science,
            &["semanticscholar"],
            UrlTemplate::with(
                "https://api.semanticscholar.org/graph/v1/paper/search?query=",
                "&limit=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "openaire-datasets",
            EngineTab::Science,
            &["openaire"],
            UrlTemplate::with(
                "https://api.openaire.eu/search/publications?title=",
                "&size=20",
            ),
            super::JsonShape::Results,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "openaire-publications",
            EngineTab::Science,
            &["openaire"],
            UrlTemplate::with(
                "https://api.openaire.eu/search/publications?title=",
                "&size=20",
            ),
            super::JsonShape::Results,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "pdbe",
            EngineTab::Science,
            &["pdbe"],
            UrlTemplate::with(
                "https://www.ebi.ac.uk/pdbe/api/pdb/entry/search?q=",
                "&rows=20",
            ),
            super::JsonShape::Items,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "wikispecies",
            EngineTab::Science,
            &["wikimedia"],
            UrlTemplate::with(
                "https://species.wikimedia.org/w/api.php?action=query&list=search&srsearch=",
                "&format=json&srlimit=20",
            ),
            super::JsonShape::SearchResults,
            Capabilities::default(),
        ),
    ]
}

/// The Files, books and torrents tab.
pub fn files() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "annas-archive",
            EngineTab::Files,
            &["annas"],
            UrlTemplate::with("https://annas-archive.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "library-genesis",
            EngineTab::Files,
            &["librarygenesis"],
            UrlTemplate::with("https://libgen.is/search.php?req=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "1337x",
            EngineTab::Files,
            &["1337x"],
            UrlTemplate::with("https://1337x.to/search/", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "bt4g",
            EngineTab::Files,
            &["bt4g"],
            UrlTemplate::with("https://bt4g.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "btdigg",
            EngineTab::Files,
            &["btdigg"],
            UrlTemplate::with("https://btdig.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "findfiles",
            EngineTab::Files,
            &["findfiles"],
            UrlTemplate::with("https://www.findfiles.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "kickass",
            EngineTab::Files,
            &["kickass"],
            UrlTemplate::with("https://kickasstorrents.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "nyaa",
            EngineTab::Files,
            &["nyaa"],
            UrlTemplate::with("https://nyaa.si/?f=0&q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "openrepos",
            EngineTab::Files,
            &["openrepos"],
            UrlTemplate::with("https://openrepos.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "the-pirate-bay",
            EngineTab::Files,
            &["thepiratebay"],
            UrlTemplate::with("https://thepiratebay.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "solidtorrents",
            EngineTab::Files,
            &["solidtorrents"],
            UrlTemplate::with("https://solidtorrents.to/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "tokyo-toshokan",
            EngineTab::Files,
            &["tokyotoshokan"],
            UrlTemplate::with("https://www.tokyotosho.info/?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "wikimedia-commons-files",
            EngineTab::Files,
            &["wikimedia"],
            UrlTemplate::with("https://commons.wikimedia.org/w/index.php?search=", "&ns=6"),
            Capabilities::default(),
        ),
    ]
}

/// The Social media and forums tab.
pub fn social() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "9gag",
            EngineTab::Social,
            &["9gag"],
            UrlTemplate::with("https://9gag.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "boardreader-social",
            EngineTab::Social,
            &["boardreader"],
            UrlTemplate::with("https://boardreader.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "lemmy-comments",
            EngineTab::Social,
            &["lemmy"],
            UrlTemplate::new("https://lemmy.world/search?q=&type=Comments"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "lemmy-communities",
            EngineTab::Social,
            &["lemmy"],
            UrlTemplate::new("https://lemmy.world/search?q=&type=Communities"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "lemmy-posts",
            EngineTab::Social,
            &["lemmy"],
            UrlTemplate::new("https://lemmy.world/search?q=&type=Posts"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "lemmy-users",
            EngineTab::Social,
            &["lemmy"],
            UrlTemplate::new("https://lemmy.world/search?q=&type=Users"),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mastodon-hashtags",
            EngineTab::Social,
            &["mastodon"],
            UrlTemplate::with("https://mastodon.social/explore/tags?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mastodon-users",
            EngineTab::Social,
            &["mastodon"],
            UrlTemplate::with("https://mastodon.social/explore/people?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "tootfinder",
            EngineTab::Social,
            &["tootfinder"],
            UrlTemplate::with("https://tootfinder.com/search?q=", ""),
            Capabilities::default(),
        ),
    ]
}

/// Every engine of the second tier.
pub fn all() -> Vec<EngineSpec> {
    let mut engines = videos();
    engines.extend(maps());
    engines.extend(music());
    engines.extend(science());
    engines.extend(files());
    engines.extend(social());
    engines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::engine::EngineTab;

    #[test]
    fn every_second_tier_engine_answers_without_a_credential() {
        for engine in all() {
            assert!(
                !engine.capabilities.token_required,
                "{} needs a token",
                engine.name
            );
        }
    }

    #[test]
    fn the_second_tier_covers_the_remaining_tabs() {
        let tabs: std::collections::BTreeSet<EngineTab> = all().iter().map(|e| e.tab).collect();
        for tab in [
            EngineTab::Videos,
            EngineTab::Maps,
            EngineTab::Music,
            EngineTab::Science,
            EngineTab::Files,
            EngineTab::Social,
        ] {
            assert!(tabs.contains(&tab), "missing {tab:?}");
        }
    }
}
