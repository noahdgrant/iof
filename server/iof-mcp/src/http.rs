//! The remote transport: MCP's Streamable HTTP, with no sessions. Each POST stands alone,
//! so every one is checked with the key it carries.

use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::{Backend, Server};

/// A tower service that answers MCP over Streamable HTTP.
pub type HttpService<B> = StreamableHttpService<Server<B>, NeverSessionManager>;

impl<B: Backend> Server<B> {
    /// This server as an HTTP service. It authenticates nothing: put it behind the check
    /// of a key.
    ///
    /// A request with an `Origin` header is refused, as MCP asks against DNS rebinding:
    /// IoF has no browser client. Any `Host` is taken, since IoF does not know the names
    /// its operator gives it, and the body's size is the caller's to limit.
    pub fn into_http_service(self) -> HttpService<B> {
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .disable_allowed_hosts()
            .enforce_origin_validation()
            .with_max_request_body_bytes(usize::MAX);
        StreamableHttpService::new(move || Ok(self.clone()), Arc::default(), config)
    }
}
