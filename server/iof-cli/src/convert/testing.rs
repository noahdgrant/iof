//! The helper every source's tests use: convert a sample, compare the file and both forms
//! of the report with golden files, and import the file with a dry run on a test server.
//! `IOF_BLESS=1` writes the golden files instead. See "Testing a source" in
//! design/converters.md.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use clap::{Arg, Command};

use super::model::Holdings;
use super::source::{Given, Reading, Source};

use iof_server::roles::{Access, Role};
use iof_server::{api, database, keys};
use iof_server_test_support::database as test_database;

/// The time the test server reads, in Unix milliseconds.
const NOW: i64 = 1_764_633_600_000;

/// The folder of a source's samples.
pub fn samples(source: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/convert/sources")
        .join(source)
        .join("samples")
}

/// Checks each folder under `samples` as a case of `source`.
pub fn check_samples(source: &dyn Source, samples: &Path) {
    let mut cases: Vec<PathBuf> = std::fs::read_dir(samples)
        .unwrap_or_else(|error| panic!("{}: {error}", samples.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(!cases.is_empty(), "{} holds no case", samples.display());
    for case in cases {
        check_sample(source, &case, &[]);
    }
}

/// Converts the case in the folder `case` with the arguments in its `args` and then
/// `more`, such as the `--url` of an API's stand-in, and with the environment in its `env`.
/// Compares the outputs with `file.json`, `report.json` and `report.txt`, checks that no
/// value of `env` is in them, and dry-runs the file on a test server.
pub fn check_sample(source: &dyn Source, case: &Path, more: &[String]) {
    let name = case.display().to_string();
    let read = |file: &str| std::fs::read_to_string(case.join(file)).ok();
    let mut args: Vec<String> = read("args")
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    args.extend(more.iter().cloned());
    let environment: Vec<(String, String)> = read("env")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let secrets: Vec<String> = environment.iter().map(|(_, value)| value.clone()).collect();

    let matches = super::command(source)
        .no_binary_name(true)
        .try_get_matches_from(&args)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    let given = Given::new(
        matches,
        case.to_path_buf(),
        Box::new(move |key| {
            environment
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        }),
        Duration::ZERO,
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (file, report) = runtime
        .block_on(super::convert(source, &given))
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    let outputs = [
        ("file.json", file.clone()),
        ("report.json", report.json()),
        ("report.txt", report.text()),
    ];
    for (golden, text) in &outputs {
        for secret in &secrets {
            assert!(
                !text.contains(secret.as_str()),
                "{name}: {golden} holds a credential"
            );
        }
        if std::env::var_os("IOF_BLESS").is_some() {
            std::fs::write(case.join(golden), text).unwrap();
        } else {
            let expected = read(golden).unwrap_or_else(|| {
                panic!("{name} has no {golden}: run the test with IOF_BLESS=1 and read it")
            });
            assert_eq!(*text, expected, "{name}: {golden} differs");
        }
    }
    runtime.block_on(dry_run(&name, &file));
}

/// Imports `file` with a dry run into an empty project, which must accept it.
async fn dry_run(name: &str, file: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let pool = database::pool(&path).await.unwrap();
    let mut connection = pool.acquire().await.unwrap();
    let admin = Access {
        role: Role::Admin,
        groups: None,
        own_flags: false,
    };
    let (_, key) = keys::create(
        &mut connection,
        "alice",
        keys::Kind::Operator,
        Some(&admin),
        "test",
        0,
    )
    .await
    .unwrap();
    drop(connection);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = api::router(pool, false, Arc::new(|| NOW), Vec::new());
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let client =
        iof_client::Client::new(&url, &key, Duration::ZERO, Duration::from_secs(30)).unwrap();
    let preview = client.preview_import(file).await;
    server.abort();
    if let Err(error) = preview {
        panic!("{name}: the dry run refused the file: {error}");
    }
}

/// A source for the shared rules' samples: it reads `Holdings` as JSON from the file given.
pub struct HoldingsSource;

pub static HOLDINGS: HoldingsSource = HoldingsSource;

impl Source for HoldingsSource {
    fn name(&self) -> &'static str {
        "test"
    }

    fn command(&self) -> Command {
        Command::new("test").arg(Arg::new("file").required(true))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let text = given.read_file("file")?;
            serde_json::from_str::<Holdings>(&text)
                .map_err(|error| crate::Error::CannotRun(format!("holdings: {error}")))
        })
    }
}
