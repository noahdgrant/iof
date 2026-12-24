//! What the tests of the server's packages share: the database a test runs against, the
//! test plugins of `server/plugins`, built, a local HTTPS source that publishes them, and how
//! a test waits.
//! Each package's other test support stays in its own `tests/`.

pub mod component;
pub mod database;
pub mod source;
pub mod wait;
