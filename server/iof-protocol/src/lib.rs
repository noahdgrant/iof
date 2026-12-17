//! IoF's messages, the flag set and the report, as `protocol/iof.cddl` defines them, and the
//! order of versions that group conditions compare by, which the server and `iof` share.
//! See `design/protocol/decisions/2026-12-10-reported-field-values.md`.

pub mod condition_version;
pub mod flag_set;
pub mod report;
#[cfg(feature = "test-support")]
pub mod vectors;
