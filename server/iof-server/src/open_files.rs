//! How many files the server may hold open, each connection being one. systemd and Docker
//! start a program with a soft limit of 1,024 and a hard limit far above it, for programs
//! that use `select`, and leave it to the rest to raise their own. See "The edge" in the
//! server design.

use std::io;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// How long a server that cannot accept connections stays silent after it said so.
const QUIET: Duration = Duration::from_secs(60);

/// Raises the soft limit to the hard one. A server that may not still serves, up to the
/// limit it has, and says so.
pub fn raise() {
    let limit = getrlimit(Resource::Nofile);
    if limit.current == limit.maximum {
        return;
    }
    let raised = Rlimit {
        current: limit.maximum,
        maximum: limit.maximum,
    };
    if let Err(error) = setrlimit(Resource::Nofile, raised) {
        eprintln!(
            "iof-server: cannot raise its limit of {} open files: {error}",
            words(limit.current)
        );
    }
}

/// Says that connections cannot be accepted, once in each [`QUIET`], as the server tries
/// again many times a second.
#[derive(Default)]
pub(crate) struct Refusals(Mutex<Option<Instant>>);

impl Refusals {
    pub(crate) fn say(&self, error: &io::Error) {
        let mut said = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if said.is_some_and(|at| at.elapsed() < QUIET) {
            return;
        }
        *said = Some(Instant::now());
        eprintln!("iof-server: cannot accept connections: {}", why(error));
    }
}

fn why(error: &io::Error) -> String {
    if error.raw_os_error() != Some(libc::EMFILE) {
        return error.to_string();
    }
    format!(
        "it holds all of the {} files it may have open, and each connection is one. No new \
         connection, an operator's included, is answered until another closes: raise its hard \
         limit, which is LimitNOFILE under systemd and --ulimit nofile in Docker",
        words(getrlimit(Resource::Nofile).current)
    )
}

fn words(limit: Option<u64>) -> String {
    limit.map_or_else(|| "unlimited".to_owned(), |limit| limit.to_string())
}
