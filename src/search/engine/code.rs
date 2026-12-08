//! The IT, software, code and technical-knowledge tab: the places a developer
//! actually looks.
//!
//! What it is: package registries, source forges, model and dataset hubs, Q&A
//! sites, software wikis, documentation sites and technical news.
//!
//! What it guarantees: none of these engines needs a credential to be called.
//! The forges and the hubs all answer an unauthenticated query; the ones that
//! do rate-limit are declared as such in their capabilities, and the caller
//! is expected to space them out.
//!
//! What it deliberately does not do: it does not federate the code tab into
//! the general web search. A code question wants this tab, and the plan
//! chooses the tab.

use super::{Capabilities, EngineSpec, EngineTab, UrlTemplate};

/// The application stores.
pub fn application_stores() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "apkmirror",
            EngineTab::Code,
            &["apkmirror"],
            UrlTemplate::with("https://apkmirror.com/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "app-store",
            EngineTab::Code,
            &["apple"],
            UrlTemplate::with("https://apps.apple.com/us/search?term=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "fdroid",
            EngineTab::Code,
            &["fdroid"],
            UrlTemplate::with("https://f-droid.org/en/search/?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "google-play-apps",
            EngineTab::Code,
            &["google"],
            UrlTemplate::with("https://play.google.com/store/search?q=", "&c=apps"),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
    ]
}

/// The operating-system package repositories.
pub fn os_packages() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "alpine-packages",
            EngineTab::Code,
            &["alpine"],
            UrlTemplate::with("https://pkgs.alpinelinux.org/packages?name=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "cachyos-packages",
            EngineTab::Code,
            &["cachyos"],
            UrlTemplate::with("https://pkgs.cachyos.org/packages?name=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "void-packages",
            EngineTab::Code,
            &["void"],
            UrlTemplate::with("https://voidlinux.org/packages/?q=", ""),
            Capabilities::default(),
        ),
    ]
}

/// The language package registries.
pub fn language_packages() -> Vec<EngineSpec> {
    vec![
        EngineSpec::json(
            "crates-io",
            EngineTab::Code,
            &["crates"],
            UrlTemplate::with("https://crates.io/api/v1/crates?q=", "&per_page=20"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "npm",
            EngineTab::Code,
            &["npm"],
            UrlTemplate::with("https://registry.npmjs.org/-/v1/search?text=", "&size=20"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "pypi",
            EngineTab::Code,
            &["pypi"],
            UrlTemplate::with("https://pypi.org/search/?q=", ""),
            super::JsonShape::Items,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "rubygems",
            EngineTab::Code,
            &["rubygems"],
            UrlTemplate::with("https://rubygems.org/api/v1/search.json?query=", ""),
            super::JsonShape::Items,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "nuget",
            EngineTab::Code,
            &["nuget"],
            UrlTemplate::with(
                "https://azuresearch-usnc.nuget.org/query?q=",
                "&take=20&prerelease=false",
            ),
            super::JsonShape::Results,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "packagist",
            EngineTab::Code,
            &["packagist"],
            UrlTemplate::with("https://packagist.org/search.json?q=", "&per_page=20"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "hex",
            EngineTab::Code,
            &["hex"],
            UrlTemplate::with("https://hex.pm/api/packages?search=", ""),
            super::JsonShape::Items,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "metacpan",
            EngineTab::Code,
            &["metacpan"],
            UrlTemplate::with(
                "https://fastapi.metacpan.org/v1/release/_search?q=",
                "&size=20",
            ),
            super::JsonShape::Results,
            Capabilities::default(),
        ),
        EngineSpec::json(
            "pub-dev",
            EngineTab::Code,
            &["pub"],
            UrlTemplate::with("https://pub.dev/api/search?q=", ""),
            super::JsonShape::Items,
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "pkg-go-dev",
            EngineTab::Code,
            &["golang"],
            UrlTemplate::with("https://pkg.go.dev/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "lib-rs",
            EngineTab::Code,
            &["lib-rs"],
            UrlTemplate::with("https://lib.rs/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "hoogle",
            EngineTab::Code,
            &["hoogle"],
            UrlTemplate::with("https://hoogle.haskell.org/?hoogle=", ""),
            Capabilities::default(),
        ),
        EngineSpec::json(
            "docker-hub",
            EngineTab::Code,
            &["docker"],
            UrlTemplate::with(
                "https://hub.docker.com/v2/search/repositories/?query=",
                "&page_size=20",
            ),
            super::JsonShape::Results,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
    ]
}

/// The source forges, model and dataset hubs.
pub fn forges_and_hubs() -> Vec<EngineSpec> {
    vec![
        EngineSpec::serp(
            "github",
            EngineTab::Code,
            &["github"],
            UrlTemplate::with("https://github.com/search?q=", "&type=repositories"),
            Capabilities {
                pagination: true,
                time_range: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "gitlab",
            EngineTab::Code,
            &["gitlab"],
            UrlTemplate::with("https://gitlab.com/search?search=", "&scope=blobs"),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "bitbucket",
            EngineTab::Code,
            &["bitbucket"],
            UrlTemplate::with("https://bitbucket.org/repo/all?name=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "codeberg",
            EngineTab::Code,
            &["codeberg"],
            UrlTemplate::with("https://codeberg.org/explore/repos?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "gitea",
            EngineTab::Code,
            &["gitea"],
            UrlTemplate::with("https://gitea.com/explore/repos?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "sourcehut",
            EngineTab::Code,
            &["sourcehut"],
            UrlTemplate::with("https://sr.ht/projects?search=", ""),
            Capabilities::default(),
        ),
        EngineSpec::json(
            "huggingface-models",
            EngineTab::Code,
            &["huggingface"],
            UrlTemplate::with("https://huggingface.co/api/models?search=", "&limit=20"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "huggingface-datasets",
            EngineTab::Code,
            &["huggingface"],
            UrlTemplate::with("https://huggingface.co/api/datasets?search=", "&limit=20"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "huggingface-spaces",
            EngineTab::Code,
            &["huggingface"],
            UrlTemplate::with("https://huggingface.co/api/spaces?search=", "&limit=20"),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "ollama",
            EngineTab::Code,
            &["ollama"],
            UrlTemplate::with("https://ollama.com/search?q=", ""),
            Capabilities::default(),
        ),
    ]
}

/// The Q&A sites, communities, wikis, documentation and technical news.
pub fn docs_and_communities() -> Vec<EngineSpec> {
    vec![
        EngineSpec::json(
            "stackoverflow",
            EngineTab::Code,
            &["stackexchange"],
            UrlTemplate::with(
                "https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&q=",
                "&site=stackoverflow&pagesize=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "ask-ubuntu",
            EngineTab::Code,
            &["stackexchange"],
            UrlTemplate::with(
                "https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&q=",
                "&site=askubuntu&pagesize=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "super-user",
            EngineTab::Code,
            &["stackexchange"],
            UrlTemplate::with(
                "https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&q=",
                "&site=superuser&pagesize=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "caddy-community",
            EngineTab::Code,
            &["discourse"],
            UrlTemplate::with("https://caddy.community/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "discuss-python",
            EngineTab::Code,
            &["discourse"],
            UrlTemplate::with("https://discuss.python.org/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "pi-hole-community",
            EngineTab::Code,
            &["discourse"],
            UrlTemplate::with("https://discourse.pi-hole.net/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "arch-wiki",
            EngineTab::Code,
            &["mediawiki"],
            UrlTemplate::with("https://wiki.archlinux.org/index.php?search=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "fsf-directory",
            EngineTab::Code,
            &["mediawiki"],
            UrlTemplate::with("https://directory.fsf.org/wiki/Special:Search?search=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "gentoo-wiki",
            EngineTab::Code,
            &["mediawiki"],
            UrlTemplate::with("https://wiki.gentoo.org/index.php?search=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "nixos-wiki",
            EngineTab::Code,
            &["mediawiki"],
            UrlTemplate::with("https://wiki.nixos.org/index.php?search=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mankier",
            EngineTab::Code,
            &["mankier"],
            UrlTemplate::with("https://mankier.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "mdn",
            EngineTab::Code,
            &["mdn"],
            UrlTemplate::with("https://developer.mozilla.org/en-US/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::json(
            "microsoft-learn",
            EngineTab::Code,
            &["microsoft"],
            UrlTemplate::with(
                "https://learn.microsoft.com/api/search?search=",
                "&locale=en-us&$top=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "nvd",
            EngineTab::Code,
            &["nvd"],
            UrlTemplate::with(
                "https://services.nvd.nist.gov/rest/json/cves/2.0?keywordSearch=",
                "&resultsPerPage=20",
            ),
            super::JsonShape::Items,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "anaconda",
            EngineTab::Code,
            &["anaconda"],
            UrlTemplate::with("https://www.anaconda.com/search?q=", ""),
            Capabilities::default(),
        ),
        EngineSpec::serp(
            "habr",
            EngineTab::Code,
            &["habr"],
            UrlTemplate::with("https://habr.com/ru/search/?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
        EngineSpec::json(
            "hn",
            EngineTab::Code,
            &["hn"],
            UrlTemplate::with(
                "https://hn.algolia.com/api/v1/search?query=",
                "&hitsPerPage=20&tags=story",
            ),
            super::JsonShape::Hits,
            Capabilities {
                pagination: true,
                results_per_page: 20,
                ..Default::default()
            },
        )
        .with_parser(super::EngineParser::Api),
        EngineSpec::serp(
            "lobsters",
            EngineTab::Code,
            &["lobsters"],
            UrlTemplate::with(
                "https://lobste.rs/search?q=",
                "&what[]=stories&order[]=score",
            ),
            Capabilities {
                pagination: true,
                ..Default::default()
            },
        ),
        EngineSpec::serp(
            "baidu-kaifa",
            EngineTab::Code,
            &["baidu"],
            UrlTemplate::with("https://aiqicha.baidu.com/s?q=", ""),
            Capabilities {
                locale: true,
                ..Default::default()
            },
        ),
    ]
}

/// Every engine of the code tab.
pub fn all() -> Vec<EngineSpec> {
    let mut engines = application_stores();
    engines.extend(os_packages());
    engines.extend(language_packages());
    engines.extend(forges_and_hubs());
    engines.extend(docs_and_communities());
    engines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::engine::EngineTab;

    #[test]
    fn every_code_engine_answers_without_a_credential() {
        for engine in all() {
            assert!(
                !engine.capabilities.token_required,
                "{} needs a token",
                engine.name
            );
            assert_eq!(engine.tab, EngineTab::Code);
        }
    }

    #[test]
    fn the_code_tab_covers_the_forges_the_package_registries_and_the_docs() {
        let names: Vec<&str> = all().iter().map(|e| e.name).collect();
        for expected in [
            "github",
            "gitlab",
            "bitbucket",
            "codeberg",
            "gitea",
            "sourcehut",
            "crates-io",
            "npm",
            "pypi",
            "rubygems",
            "nuget",
            "packagist",
            "hex",
            "metacpan",
            "pub-dev",
            "pkg-go-dev",
            "docker-hub",
            "stackoverflow",
            "mdn",
            "nvd",
            "huggingface-models",
        ] {
            assert!(names.contains(&expected), "missing {expected}");
        }
    }
}
