//! IoF's messages, the flag set and the report, as `protocol/iof.cddl` defines them.
//! See `design/protocol/v1.1.md`.

pub mod flag_set;
pub mod report;
#[cfg(feature = "test-support")]
pub mod vectors;
