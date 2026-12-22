//! What a route does with the database, which it says by the type it takes the API as:
//! [`Reading`], [`Changing`] its project, or [`ChangingInstall`]. Each is the API as one
//! request has it, and begins the request's transactions with the turn the request takes:
//! none to read, its project's from the caller's authentication, or the install's. No route
//! begins one of its own, so how a transaction begins is said here and in `database.rs`
//! alone.
//!
//! A route takes its transaction when it needs it, not as the request arrives: what it
//! checks first, such as the caller's access, holds no turn. One that lets the database go
//! partway, to ask the decision hooks, call a plugin or write a fleet in parts, ends its
//! transaction and takes the next from here.

use std::ops::Deref;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sqlx::{Any, Transaction};

use super::{Api, Error};
use crate::database::{Budget, Turn};
use crate::keys::Caller;

/// The API for a route that only reads.
#[derive(Clone)]
pub(super) struct Reading {
    api: Api,
}

impl Reading {
    /// Begins what only reads, at one moment, with no turn.
    pub(super) async fn read(&self) -> Result<Transaction<'static, Any>, Error> {
        Ok(self.api.pool.read().await?)
    }
}

impl Deref for Reading {
    type Target = Api;

    fn deref(&self) -> &Api {
        &self.api
    }
}

impl FromRequestParts<Api> for Reading {
    type Rejection = Error;

    async fn from_request_parts(_: &mut Parts, api: &Api) -> Result<Self, Error> {
        Ok(Self { api: api.clone() })
    }
}

/// The API for a route that changes the caller's project. It reads as [`Reading`] does.
#[derive(Clone)]
pub(super) struct Changing {
    reading: Reading,
    /// The project the caller's authentication stands in.
    project: String,
}

impl Changing {
    /// Begins a change in the project, which takes its turn alone.
    pub(super) async fn begin(&self) -> Result<Transaction<'static, Any>, Error> {
        Ok(self.api.pool.begin(Turn::Change(&self.project)).await?)
    }
}

impl Deref for Changing {
    type Target = Reading;

    fn deref(&self) -> &Reading {
        &self.reading
    }
}

impl FromRequestParts<Api> for Changing {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, api: &Api) -> Result<Self, Error> {
        operators_change(parts);
        let caller = parts.extensions.get::<Caller>().ok_or_else(|| {
            Error::Internal("a route that changes its project has no caller".to_owned())
        })?;
        Ok(Self {
            reading: Reading { api: api.clone() },
            project: caller.project.clone(),
        })
    }
}

/// The API for a route that changes the install. It reads as [`Reading`] does.
#[derive(Clone)]
pub(super) struct ChangingInstall {
    reading: Reading,
}

impl ChangingInstall {
    /// Begins a change to the install, which takes the install's turn alone.
    pub(super) async fn begin(&self) -> Result<Transaction<'static, Any>, Error> {
        Ok(self.api.pool.begin(Turn::Install).await?)
    }
}

impl Deref for ChangingInstall {
    type Target = Reading;

    fn deref(&self) -> &Reading {
        &self.reading
    }
}

impl FromRequestParts<Api> for ChangingInstall {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, api: &Api) -> Result<Self, Error> {
        operators_change(parts);
        Ok(Self {
            reading: Reading { api: api.clone() },
        })
    }
}

/// Notes that the request is an operator's change, so each of its waits for a connection,
/// what it reads first included, goes before check-ins, reads and timed work: what must not
/// wait behind a fleet. See "Refusing what it cannot serve" in the server design's decision
/// on turns by project.
fn operators_change(parts: &Parts) {
    if let Some(budget) = parts.extensions.get::<Budget>() {
        budget.operator();
    }
}
