//! The IoF server: it holds flags, groups, settings and each device's reported state.
//! See `design/server.md`.

pub mod api;
mod cluster;
pub mod conditions;
pub mod config;
mod connector_fields;
pub mod database;
pub mod decision_hooks;
mod field_source;
mod freezes;
pub mod install;
pub mod keys;
pub mod last_check_ins;
mod lined;
pub mod made_groups;
mod mcp;
mod must_know;
pub mod oidc;
pub mod open_files;
pub mod people;
pub mod plugins;
pub mod projects;
pub mod reports;
pub mod resolve;
pub mod roles;
pub mod server;
pub mod sets;
mod shared;
pub mod signer;
pub mod standing;
pub mod teams;
pub mod ui;
pub mod webhooks;
