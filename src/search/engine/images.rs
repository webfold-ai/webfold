//! The Images tab: the image verticals of the general engines, the regional
//! ones, the collections and platforms, and the icon sets.
//!
//! What it is: engines that answer with pictures rather than pages.
//!
//! What it guarantees: a vertical of a general engine speaks for the same
//! index family as its parent, so an image query and a web query over the
//! same corpus are not counted as two independent opinions.

use super::{Capabilities, EngineSpec, EngineTab, UrlTemplate};

/// The image verticals of the general engines.
pub fn verticals() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "bing-images",
            EngineTab::Images,
            &["bing"],
            UrlTemplate::with("https://www.bing.com/images/search?q=", "&count=35"),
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
            "duckduckgo-images",
            EngineTab::Images,
            &["bing"],
            UrlTemplate::with(
                "https://html.duckduckgo.com/html/?q=",
                "&iax=images&ia=images",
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
            "google-images",
            EngineTab::Images,
            &["google"],
            UrlTemplate::with("https://www.google.com/search?q=", "&tbm=isch&num=20"),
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
            "google-cse-images",
            EngineTab::Images,
            &["google"],
            UrlTemplate::with("https://www.google.com/cse?cx=", "&q="),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "brave-images",
            EngineTab::Images,
            &["brave"],
            UrlTemplate::with("https://search.brave.com/images?q=", ""),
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
            "qwant-images",
            EngineTab::Images,
            &["google"],
            UrlTemplate::with("https://www.qwant.com/?q=", "&t=images"),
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
            "yandex-images",
            EngineTab::Images,
            &["yandex"],
            UrlTemplate::with("https://yandex.com/images/search?text=", ""),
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
            "ecosia-images",
            EngineTab::Images,
            &["google"],
            UrlTemplate::with("https://www.ecosia.org/images?q=", ""),
            Capabilities {
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Ecosia))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Ecosia)),
        EngineSpec::serp(
            "baidu-images",
            EngineTab::Images,
            &["baidu"],
            UrlTemplate::with(
                "https://image.baidu.com/search/index?tn=baiduimage&word=",
                "",
            ),
            Capabilities {
                locale: true,
                safe_search: true,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Baidu))
        .with_parser(super::EngineParser::Serp(crate::serp::SerpKind::Baidu)),
        EngineSpec::serp(
            "privacyswall-images",
            EngineTab::Images,
            &["privacyswall"],
            UrlTemplate::with(
                "https://search.privacyswall.org/search/secure/images/?q=",
                "",
            ),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "result-hunter-images",
            EngineTab::Images,
            &["result-hunter"],
            UrlTemplate::with("https://result-hunter.com/images?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "sogou-images",
            EngineTab::Images,
            &["sogou"],
            UrlTemplate::with("https://pic.sogou.com/pics?query=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "tusksearch-images",
            EngineTab::Images,
            &["tusksearch"],
            UrlTemplate::with("https://tusksearch.com/search/images?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "vuhuv-images",
            EngineTab::Images,
            &["vuhuv"],
            UrlTemplate::with("https://vuhuv.com/images?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "yacy-images",
            EngineTab::Images,
            &["yacy"],
            UrlTemplate::with("https://yacy.net/?query=", "&index=images"),
            Capabilities::default(),
        ),
    ]
}

/// The regional image verticals.
pub fn regional() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "naver-images",
            EngineTab::Images,
            &["naver"],
            UrlTemplate::with(
                "https://search.naver.com/search.naver?query=",
                "&where=image",
            ),
            Capabilities {
                pagination: true,
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "quark-images",
            EngineTab::Images,
            &["quark"],
            UrlTemplate::with("https://quark.sm.cn/s?q=", "&t=image"),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
    ]
}

/// The image collections and platforms.
pub fn collections() -> Vec<EngineSpec> {
    vec![
        EngineSpec::json(
            "artic",
            EngineTab::Images,
            &["artic"],
            UrlTemplate::with(
                "https://api.artic.edu/api/v1/artworks/search?q=",
                "&limit=20&fields=id,title,image_id,artist_display",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "artstation",
            EngineTab::Images,
            &["artstation"],
            UrlTemplate::with("https://www.artstation.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "findfiles-images",
            EngineTab::Images,
            &["findfiles"],
            UrlTemplate::with("https://www.findfiles.com/search/images?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "findthatmeme",
            EngineTab::Images,
            &["findthatmeme"],
            UrlTemplate::with("https://findthatmeme.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::json(
            "flickr",
            EngineTab::Images,
            &["flickr"],
            UrlTemplate::with(
                "https://www.flickr.com/services/feeds/photos_public.gne?tags=",
                "&format=json&nojsoncallback=1",
            ),
            super::JsonShape::Items,
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "frinkiac",
            EngineTab::Images,
            &["frinkiac"],
            UrlTemplate::with("https://frinkiac.com/?e=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "giphy",
            EngineTab::Images,
            &["giphy"],
            UrlTemplate::with("https://giphy.com/search/", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "imgur",
            EngineTab::Images,
            &["imgur"],
            UrlTemplate::with("https://imgur.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "ipernity",
            EngineTab::Images,
            &["ipernity"],
            UrlTemplate::with("https://www.ipernity.com/search/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::json(
            "openverse",
            EngineTab::Images,
            &["openverse"],
            UrlTemplate::with("https://api.openverse.org/v1/images/?q=", "&page_size=20"),
            super::JsonShape::Results,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "pinterest",
            EngineTab::Images,
            &["pinterest"],
            UrlTemplate::with("https://www.pinterest.com/search/pins/?q=", ""),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "public-domain-image-archive",
            EngineTab::Images,
            &["publicdomain"],
            UrlTemplate::with("https://pdimagearchive.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::json(
            "wikimedia-commons",
            EngineTab::Images,
            &["wikimedia"],
            UrlTemplate::with(
                "https://commons.wikimedia.org/w/api.php?action=query&generator=search&gsrsearch=",
                "&format=json&gsrlimit=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
    ]
}

/// The icon sets.
pub fn icons() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp("devicons", EngineTab::Images, &["devicons"], UrlTemplate::with("https://devicons.github.io/search?q=", ""), Capabilities::default()),
        EngineSpec::serp("flaticon", EngineTab::Images, &["flaticon"], UrlTemplate::with("https://www.flaticon.com/free-icons/search/?q=", ""), Capabilities::default()),
        EngineSpec::json("iconify", EngineTab::Images, &["iconify"], UrlTemplate::with("https://api.iconify.design/search?query=", "&limit=64"), super::JsonShape::Items, Capabilities { pagination: true, results_per_page: 64, ..Default::default() }),
        EngineSpec::json("lucide", EngineTab::Images, &["lucide"], UrlTemplate::with("https://lucide.dev/api/icons?q=", ""), super::JsonShape::Items, Capabilities::default()),
        EngineSpec::json("material-icons", EngineTab::Images, &["material"], UrlTemplate::with("https://fonts.google.com/metadata/icons?key=material_symbols&incomplete=true&display_limit=64", ""), super::JsonShape::Items, Capabilities::default()),
        EngineSpec::json("selfhst-icons", EngineTab::Images, &["selfhst"], UrlTemplate::with("https://selfh.st/icons/?q=", ""), super::JsonShape::Items, Capabilities::default()),
        EngineSpec::serp("uxwing", EngineTab::Images, &["uxwing"], UrlTemplate::with("https://uxwing.com/search?q=", ""), Capabilities::default()),
    ]
}

/// Every engine of the Images tab.
pub fn all() -> Vec<EngineSpec> {
    let mut engines = verticals();
    engines.extend(regional());
    engines.extend(collections());
    engines.extend(icons());
    engines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::engine::EngineTab;

    #[test]
    fn every_image_engine_is_on_the_images_tab() {
        for engine in all() {
            assert_eq!(engine.tab, EngineTab::Images);
        }
    }

    #[test]
    fn an_image_vertical_speaks_for_the_same_family_as_its_parent() {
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
        assert_eq!(family_of("bing-images"), family_of("bing"));
        assert_eq!(family_of("google-images"), family_of("google"));
        assert_eq!(family_of("qwant-images"), family_of("qwant"));
    }
}
