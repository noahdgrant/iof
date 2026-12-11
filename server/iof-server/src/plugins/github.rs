//! GitHub's releases, through its REST API with no credentials.

use reqwest::Url;
use serde::Deserialize;

use super::forge::{Asset, Forge, Listing, Release, Repository};
use super::source::{Failure, Settings, client, get};

/// How many releases one request asks for.
const PAGE: usize = 30;

/// GitHub, or a server that answers as it does.
#[derive(Debug, Clone)]
pub struct Github {
    /// Where its API is, such as `https://api.github.com`.
    api: String,
}

impl Default for Github {
    fn default() -> Self {
        Self::at("https://api.github.com")
    }
}

impl Github {
    pub fn at(api: &str) -> Self {
        Self {
            api: api.to_owned(),
        }
    }

    async fn listed(
        &self,
        settings: &Settings,
        repository: &Repository,
    ) -> Result<Vec<Release>, String> {
        let client = client(settings)?;
        let Repository { owner, name } = repository;
        let mut releases = Vec::new();
        for page in 1.. {
            let url = Url::parse(&format!(
                "{}/repos/{owner}/{name}/releases?per_page={PAGE}&page={page}",
                self.api
            ))
            .map_err(|_| "unreachable: the forge's address is not a URL".to_owned())?;
            let answer = get(settings, &client, url)
                .await
                .map_err(|failure| match failure {
                    Failure::Missing => {
                        format!("unreachable: there is no public repository {owner}/{name}")
                    }
                    Failure::Unreachable(why) => format!("unreachable: {why}"),
                })?;
            let answered: Vec<Answered> = serde_json::from_slice(&answer)
                .map_err(|_| "unreachable: its answer is not a list of releases".to_owned())?;
            let last = answered.len() < PAGE;
            releases.extend(
                answered
                    .into_iter()
                    .filter(|release| !release.draft && !release.prerelease)
                    .map(|release| Release {
                        tag: release.tag_name,
                        assets: release
                            .assets
                            .into_iter()
                            .map(|asset| Asset {
                                name: asset.name,
                                url: asset.browser_download_url,
                            })
                            .collect(),
                    }),
            );
            if last {
                break;
            }
        }
        Ok(releases)
    }
}

impl Forge for Github {
    fn releases<'a>(&'a self, settings: &'a Settings, repository: &'a Repository) -> Listing<'a> {
        Box::pin(self.listed(settings, repository))
    }
}

#[derive(Deserialize)]
struct Answered {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<AnsweredAsset>,
}

#[derive(Deserialize)]
struct AnsweredAsset {
    name: String,
    browser_download_url: String,
}
