//! `iof mcp`: the MCP server on stdin and stdout (IOF-227). Its tools come from the
//! server's own OpenAPI document, so an `iof` older than the server still offers the
//! server's actions, and each call is made with the operator's key (IOF-228). See
//! `design/mcp/v1.md`.

use iof_client::Client;
use iof_mcp::{Answer, Backend, Call, Server};

use crate::Error;

/// The operator API of the server `iof` was given, over HTTP.
struct OverHttp(Client);

impl Backend for OverHttp {
    async fn call(&self, call: Call, _: &iof_mcp::Request) -> Result<Answer, String> {
        let path: Vec<&str> = call.path.iter().map(String::as_str).collect();
        let (status, body) = self
            .0
            .request(
                &call.method,
                &path,
                &call.query,
                call.project.as_deref(),
                call.body,
            )
            .await
            .map_err(|error| error.to_string())?;
        Ok(Answer { status, body })
    }
}

/// Serves until the MCP client closes stdin. A key the server refuses stops it before it
/// answers the client.
pub(crate) async fn serve(client: Client) -> Result<(), Error> {
    let document = client.openapi().await?;
    Server::new(&document, OverHttp(client))
        .map_err(Error::CannotRun)?
        .serve_stdio()
        .await
        .map_err(Error::CannotRun)
}
