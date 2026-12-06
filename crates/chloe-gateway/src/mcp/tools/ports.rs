//! `port_publish`, `port_list` and `port_unpublish`: the same published ports as
//! `chloe-ask port` inside the VM, opened through the gateway's proxy hosts (`[api] proxy_url`).
//!
//! They only change the database, so they do not start a stopped VM; opening a URL does.

use std::time::Instant;

use chloe_controller::ports::{NewPort, PublishedPort, Scheme};
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData as McpError, tool, tool_router};
use serde::Deserialize;

use super::{ShellServer, audit, caller_of, failed, ok};

const NO_PROXY: &str = "this chloe has no proxy domain configured ([api] proxy_url), so ports cannot be opened from a browser; check a server with exec, like `curl -sS localhost:PORT`";

#[derive(Deserialize, schemars::JsonSchema)]
struct PublishParams {
    /// The port the server listens on inside the VM (localhost is enough).
    port: u16,
    /// The server speaks HTTPS (its certificate is not checked). Default false.
    #[serde(default)]
    https: bool,
    /// Pass Host and Origin as the public host instead of rewriting them to localhost:PORT.
    /// Only for apps that must see their public URL. Default false.
    #[serde(default)]
    keep_origin: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct PortParams {
    port: u16,
}

fn port_line(port: &PublishedPort) -> String {
    let mut line = format!(
        "{} ({}{})",
        port.port,
        port.scheme.as_str(),
        if port.keep_origin {
            ", keep_origin"
        } else {
            ""
        }
    );
    if let Some(url) = &port.url {
        line.push_str(&format!(": {url}"));
    }
    line
}

#[tool_router(router = ports_router, vis = "pub(super)")]
impl ShellServer {
    #[tool(
        description = "Publish an HTTP(S) server running in the workspace VM, so that the person can open it in a browser where they are signed in to chloe. Returns the URL; give it to the person. You cannot fetch the URL yourself; check the server with exec (`curl localhost:PORT`). Publishing again changes https and keep_origin. Does not start a stopped VM; opening the URL does."
    )]
    async fn port_publish(
        &self,
        Parameters(params): Parameters<PublishParams>,
        Extension(parts): Extension<axum::http::request::Parts>,
    ) -> Result<CallToolResult, McpError> {
        let caller = caller_of(&parts)?;
        let started = Instant::now();
        let ports = self.shared.controller.ports();
        let result = if ports.base().is_none() {
            failed(NO_PROXY)
        } else {
            let new = NewPort {
                port: params.port,
                scheme: if params.https {
                    Scheme::Https
                } else {
                    Scheme::Http
                },
                keep_origin: params.keep_origin,
            };
            match ports.publish(&caller.workspace, new).await {
                Ok(port) => ok(format!("published port {}", port_line(&port))),
                Err(e) => failed(e),
            }
        };
        audit(
            &caller,
            "port_publish",
            &params.port.to_string(),
            None,
            started,
        );
        Ok(result)
    }

    #[tool(description = "List the ports published from the workspace VM and their URLs.")]
    async fn port_list(
        &self,
        Extension(parts): Extension<axum::http::request::Parts>,
    ) -> Result<CallToolResult, McpError> {
        let caller = caller_of(&parts)?;
        let started = Instant::now();
        let result = match self
            .shared
            .controller
            .ports()
            .list(caller.workspace.id)
            .await
        {
            Ok(list) if list.is_empty() => ok("no ports are published".into()),
            Ok(list) => ok(list.iter().map(port_line).collect::<Vec<_>>().join("\n")),
            Err(e) => failed(e),
        };
        audit(&caller, "port_list", "", None, started);
        Ok(result)
    }

    #[tool(description = "Unpublish a port, so that its URL stops working.")]
    async fn port_unpublish(
        &self,
        Parameters(params): Parameters<PortParams>,
        Extension(parts): Extension<axum::http::request::Parts>,
    ) -> Result<CallToolResult, McpError> {
        let caller = caller_of(&parts)?;
        let started = Instant::now();
        let result = match self
            .shared
            .controller
            .ports()
            .unpublish(&caller.workspace, params.port, &caller.login)
            .await
        {
            Ok(true) => ok(format!("unpublished port {}", params.port)),
            Ok(false) => failed(format!("port {} is not published", params.port)),
            Err(e) => failed(e),
        };
        audit(
            &caller,
            "port_unpublish",
            &params.port.to_string(),
            None,
            started,
        );
        Ok(result)
    }
}
