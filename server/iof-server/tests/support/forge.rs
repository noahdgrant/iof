//! A forge made for the test, whose releases are published on the local HTTPS source.

use iof_server_test_support::database as test_database;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use iof_server::database::Pool;
use iof_server::plugins::forge::{Asset, Forge, Listing, Release, Repository};
use iof_server::plugins::source::Settings;

use super::source::{Source, sha256};

#[derive(Debug, Default)]
pub struct FakeForge {
    releases: Mutex<HashMap<String, Vec<Release>>>,
    listed: AtomicUsize,
    /// A statement run while the releases are listed, as another admin's change would be.
    meanwhile: Mutex<Option<(Pool, &'static str)>>,
}

/// One plugin of a release.
pub struct Published<'a> {
    pub plugin: &'a str,
    pub component: &'a [u8],
    pub signature: String,
}

impl FakeForge {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Releases `plugins` as `tag` of `repository`, such as `acme/watch`, with the checksum
    /// and signature of each.
    pub fn release(&self, source: &Source, repository: &str, tag: &str, plugins: &[Published<'_>]) {
        let version = tag.trim_start_matches('v');
        let mut assets = Vec::new();
        for published in plugins {
            let name = format!("iof-plugin-{}-{version}.wasm", published.plugin);
            let sum = format!("{}  {name}\n", sha256(published.component));
            for (ending, bytes) in [
                ("", published.component),
                (".sha256", sum.as_bytes()),
                (".minisig", published.signature.as_bytes()),
            ] {
                let path = format!("/{repository}/{tag}/{name}{ending}");
                source.put(&path, bytes);
                assets.push(Asset {
                    name: format!("{name}{ending}"),
                    url: format!("{}{path}", source.url),
                });
            }
        }
        self.releases
            .lock()
            .unwrap()
            .entry(repository.to_owned())
            .or_default()
            .push(Release {
                tag: tag.to_owned(),
                assets,
            });
    }

    /// Takes the assets ending like this out of every release of `repository`.
    pub fn without(&self, repository: &str, ending: &str) {
        for release in self.releases.lock().unwrap().get_mut(repository).unwrap() {
            release.assets.retain(|asset| !asset.name.ends_with(ending));
        }
    }

    pub fn meanwhile(&self, pool: Pool, statement: &'static str) {
        *self.meanwhile.lock().unwrap() = Some((pool, statement));
    }

    /// How many times releases have been listed.
    pub fn listed(&self) -> usize {
        self.listed.load(Ordering::SeqCst)
    }
}

impl Forge for FakeForge {
    fn releases<'a>(&'a self, _: &'a Settings, repository: &'a Repository) -> Listing<'a> {
        self.listed.fetch_add(1, Ordering::SeqCst);
        let key = format!("{}/{}", repository.owner, repository.name);
        let found = self.releases.lock().unwrap().get(&key).cloned();
        let meanwhile = self.meanwhile.lock().unwrap().take();
        Box::pin(async move {
            if let Some((pool, statement)) = meanwhile {
                sqlx::query(statement)
                    .execute(&mut *test_database::connection(&pool).await)
                    .await
                    .unwrap();
            }
            found.ok_or_else(|| format!("unreachable: there is no public repository {key}"))
        })
    }
}
