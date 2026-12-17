//! IoF's messages, the flag set and the report, as `protocol/iof.cddl` defines them.
//! See `design/protocol/decisions/2026-12-10-reported-field-values.md`.

pub mod flag_set;
pub mod report;
#[cfg(feature = "test-support")]
pub mod vectors;
pub mod version;
