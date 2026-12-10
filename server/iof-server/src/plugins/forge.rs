//! The one seam to a forge, the host of a plugin's repository, and the source that names a
//! release of it (IOF-303). See "Sources" in `design/plugin-sources/v1.md`.

use std::pin::Pin;

use semver::Version;

use super::source::Settings;
use crate::projects;

/// Lists a repository's published releases.
pub trait Forge: std::fmt::Debug + Send + Sync {
    /// Every release but the drafts and pre-releases. The error is the reason.
    fn releases<'a>(&'a self, settings: &'a Settings, repository: &'a Repository) -> Listing<'a>;
}

pub type Listing<'a> = Pin<Box<dyn Future<Output = Result<Vec<Release>, String>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub owner: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub assets: Vec<Asset>,
}

impl Release {
    /// The version its tag names: `v1.2.0` and `1.2.0` are both 1.2.0.
    pub fn version(&self) -> &str {
        self.tag.strip_prefix('v').unwrap_or(&self.tag)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

/// What a source that names a release begins with.
pub const SCHEME: &str = "github:";

/// `github:<owner>/<repo>[/<plugin>]@<version>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseSource {
    pub repository: Repository,
    /// The plugin, named when a release holds more than one.
    pub plugin: Option<String>,
    pub version: String,
}

/// Whether `part` is an owner's or a repository's name, and so stays one segment of a path.
fn segment(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

impl ReleaseSource {
    /// `None` when `source` names no release, such as a URL.
    pub fn parse(source: &str) -> Option<Result<Self, String>> {
        let rest = source.strip_prefix(SCHEME)?;
        let parsed = || {
            let (path, version) = rest.split_once('@')?;
            let mut parts = path.split('/');
            let owner = parts.next().filter(|part| segment(part))?;
            let name = parts.next().filter(|part| segment(part))?;
            let plugin = parts.next();
            if parts.next().is_some()
                || plugin.is_some_and(|plugin| !projects::valid_name(plugin))
                || Version::parse(version).is_err()
            {
                return None;
            }
            Some(Self {
                repository: Repository {
                    owner: owner.to_owned(),
                    name: name.to_owned(),
                },
                plugin: plugin.map(str::to_owned),
                version: version.to_owned(),
            })
        };
        Some(parsed().ok_or_else(|| {
            format!(
                "unreachable: write a release as {SCHEME}<owner>/<repo>@<version>, or \
                 {SCHEME}<owner>/<repo>/<plugin>@<version>"
            )
        }))
    }

    /// The source as it is written.
    pub fn written(&self) -> String {
        let Repository { owner, name } = &self.repository;
        let plugin = self
            .plugin
            .as_ref()
            .map_or_else(String::new, |plugin| format!("/{plugin}"));
        format!("{SCHEME}{owner}/{name}{plugin}@{}", self.version)
    }

    /// Which of the release's plugins is meant: the one the source names, or else the only
    /// one, or else `otherwise`. A source that names none comes to name it when the release
    /// holds several.
    pub fn plugin_in(
        &mut self,
        release: &Release,
        otherwise: Option<&str>,
    ) -> Result<String, String> {
        if let Some(plugin) = &self.plugin {
            return Ok(plugin.clone());
        }
        let ending = format!("-{}.wasm", release.version());
        let mut held: Vec<&str> = release
            .assets
            .iter()
            .filter_map(|asset| {
                asset
                    .name
                    .strip_prefix("iof-plugin-")?
                    .strip_suffix(&ending)
            })
            .filter(|plugin| projects::valid_name(plugin))
            .collect();
        held.sort_unstable();
        match (held.as_slice(), otherwise) {
            ([only], _) => Ok((*only).to_owned()),
            ([], _) => Err(format!(
                "unreachable: the release has no asset iof-plugin-<name>{ending}"
            )),
            (several, Some(wanted)) if several.contains(&wanted) => {
                self.plugin = Some(wanted.to_owned());
                Ok(wanted.to_owned())
            }
            (several, _) => Err(format!(
                "unreachable: the release holds more than one plugin, so name one of them in \
                 the source: {}",
                several.join(", ")
            )),
        }
    }
}
