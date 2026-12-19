//! IoF's MCP server (IOF-227): a tool for each operation of the operator API, made from
//! its OpenAPI document, so a new route is a new tool with no change here, and one for each
//! action of each plugin on in the project, made from what the plugin describes. A tool call
//! becomes one call of that route through a [`Backend`], which carries the key: the API
//! alone decides what the key may do (IOF-228) and writes the change log (IOF-229). IoF's
//! guides and the project's plugins' guides are resources, read through the API too
//! (IOF-398). See `design/mcp.md`.

use std::future::Future;
use std::sync::Arc;

use rmcp::ErrorData;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListResourcesResult, ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams,
    ReadResourceResponse, ReadResourceResult, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use serde_json::{Value, json};

mod actions;
mod guides;
#[cfg(feature = "http")]
mod http;
mod tools;

use tools::Operation;

pub use actions::{Choice, choices};
#[cfg(feature = "http")]
pub use http::HttpService;
/// What a transport tells the backend of a request, such as its HTTP headers.
pub use rmcp::model::Extensions as Request;

/// What an MCP client is told about the server as it connects.
const INSTRUCTIONS: &str = "\
The operator API of an IoF server, which turns new firmware behaviour on and off on IoT \
devices. Each tool is one route of the API and runs with the role and limits of the API key \
this server was given; a refusal says what the call needed. Every change is real, reaches \
devices at their next check-in and is recorded in the change log under that key. IoF's \
guides, as of the server's version, and the guides of the project's plugins are resources: \
read the one that covers a task before you start it.";

/// One call of the operator API.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// The HTTP method, in capitals.
    pub method: String,
    /// The segments of the path after `/v1`, not yet percent-encoded.
    pub path: Vec<String>,
    pub query: Vec<(String, String)>,
    /// The project to act in, in place of the connection's.
    pub project: Option<String>,
    pub body: Option<Value>,
}

/// The API's answer to a call: any status, a refusal included.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    /// `None` when the answer has no body.
    pub body: Option<Value>,
}

/// How a call reaches the operator API with the caller's key.
pub trait Backend: Send + Sync + 'static {
    /// Makes the call. `request` is what the transport knows of the MCP request, such as
    /// its HTTP headers. The error is a sentence: there was no answer to give.
    fn call(
        &self,
        call: Call,
        request: &Request,
    ) -> impl Future<Output = Result<Answer, String>> + Send;
}

/// The MCP server over one backend. Cloning it shares both.
pub struct Server<B> {
    operations: Arc<[Operation]>,
    /// The API lists plugins' actions, so each is a tool.
    lists_actions: bool,
    /// Whether the API lists the plugins' attachments, which a server before them does not.
    lists_attachments: bool,
    backend: Arc<B>,
}

impl<B> Clone for Server<B> {
    fn clone(&self) -> Self {
        Self {
            operations: self.operations.clone(),
            lists_actions: self.lists_actions,
            lists_attachments: self.lists_attachments,
            backend: self.backend.clone(),
        }
    }
}

impl<B: Backend> Server<B> {
    /// A server with a tool for each operation under `/v1` in `openapi`. The error is a
    /// sentence naming what in the document can't be made into a tool.
    pub fn new(openapi: &Value, backend: B) -> Result<Self, String> {
        let operations: Arc<[Operation]> = tools::operations(openapi)?.into();
        let lists = |name: &str| {
            operations
                .iter()
                .any(|operation| operation.tool.name == name)
        };
        let lists_actions = lists(actions::LISTING);
        let lists_attachments = lists(actions::ATTACHMENTS);
        Ok(Self {
            operations,
            lists_actions,
            lists_attachments,
            backend: Arc::new(backend),
        })
    }

    /// Serves one client over `transport` until it closes.
    pub async fn serve<T, E, A>(
        self,
        transport: T,
    ) -> Result<rmcp::service::RunningService<RoleServer, Self>, String>
    where
        T: rmcp::transport::IntoTransport<RoleServer, E, A>,
        E: std::error::Error + Send + Sync + 'static,
    {
        rmcp::service::ServiceExt::serve(self, transport)
            .await
            .map_err(|error| format!("the MCP client did not connect: {error}"))
    }

    /// Serves one client on stdin and stdout until it closes stdin.
    #[cfg(feature = "stdio")]
    pub async fn serve_stdio(self) -> Result<(), String> {
        let running = self.serve(rmcp::transport::stdio()).await?;
        running
            .waiting()
            .await
            .map(|_| ())
            .map_err(|error| format!("the MCP server stopped: {error}"))
    }

    fn operation(&self, name: &str) -> Option<&Operation> {
        self.operations
            .iter()
            .find(|operation| operation.tool.name == name)
    }

    /// The plugins' actions in the connection's project, if the API lists them, with their
    /// strings' choices read where `choices` asks, as the tools are listed.
    async fn actions(&self, request: &Request, choices: bool) -> Vec<actions::Action> {
        let mut tools = Vec::new();
        if self.lists_actions {
            tools.extend(actions::listed(&*self.backend, request, choices).await);
        }
        if self.lists_attachments {
            let attached = actions::attached(&*self.backend, request, choices).await;
            // An action's tool keeps its name.
            let kept: Vec<actions::Action> = attached
                .into_iter()
                .filter(|attaching| {
                    !tools
                        .iter()
                        .any(|action| action.tool.name == attaching.tool.name)
                })
                .collect();
            tools.extend(kept);
        }
        tools
    }
}

impl<B: Backend> ServerHandler for Server<B> {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .build();
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new("iof", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let mut tools: Vec<_> = self.operations.iter().map(|op| op.tool.clone()).collect();
        let actions = self.actions(&context.extensions, true).await;
        tools.extend(actions.into_iter().map(|action| action.tool));
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let answer = self.backend.call(guides::list(), &context.extensions).await;
        Ok(ListResourcesResult::with_all_items(guides::resources(
            answer,
        )?))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let call = guides::read(&request.uri).ok_or_else(|| {
            ErrorData::resource_not_found(format!("no resource is {}", request.uri), None)
        })?;
        let answer = self.backend.call(call, &context.extensions).await;
        Ok(ReadResourceResult::new(vec![guides::contents(answer)?]).into())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.unwrap_or_default();
        let call = if let Some(operation) = self.operation(&request.name) {
            match operation.call(arguments) {
                Ok(call) => call,
                Err(why) => return Ok(failed(why).into()),
            }
        } else {
            let actions = self.actions(&context.extensions, false).await;
            let action = actions
                .iter()
                .find(|action| action.tool.name == request.name)
                .ok_or_else(|| {
                    ErrorData::invalid_params(
                        format!("no tool is named \"{}\"", request.name),
                        None,
                    )
                })?;
            action.call(arguments)
        };
        let answer = self.backend.call(call, &context.extensions).await;
        Ok(match answer {
            Ok(answer) => result(answer),
            Err(why) => failed(why),
        }
        .into())
    }
}

/// A call that reached no answer, or could not be made.
fn failed(why: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(why)])
}

/// The API's answer as a tool's result. A refusal fails the call with the status and the
/// API's sentence.
fn result(answer: Answer) -> CallToolResult {
    if !(200..300).contains(&answer.status) {
        let reason = answer
            .body
            .as_ref()
            .and_then(|body| body["error"].as_str())
            .unwrap_or("no reason given");
        return CallToolResult::structured_error(json!({"status": answer.status, "error": reason}));
    }
    match answer.body {
        Some(body) => CallToolResult::structured(body),
        None => CallToolResult::success(vec![ContentBlock::text("Done.")]),
    }
}
