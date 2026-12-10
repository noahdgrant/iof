//! The connector conformance suite: the tests a connector must pass to carry flag sets
//! and reports between devices and IoF, as the protocol design's connector interface
//! defines it. It runs an unchanged `iof-server` and drives the connector through the
//! adapter the connector ships. `README.md` defines the adapter.

mod adapter;
mod checks;
mod proxy;
mod report;
mod server;

pub use checks::{CHECKS, Options, Outcome, run};
