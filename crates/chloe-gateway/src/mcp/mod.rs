//! The MCP server that chat AIs use to operate a workspace's shell (stage 29).
//!
//! ```text
//! GET  /.well-known/oauth-protected-resource[/mcp]   where to get tokens for /mcp (RFC 9728)
//! GET  /.well-known/oauth-authorization-server       the authorization server (RFC 8414)
//! GET  /oauth/authorize                              sign in, pick a workspace, consent
//! POST /oauth/authorize                              the consent form
//! POST /oauth/register, /oauth/token, /oauth/revoke  oauth-as (RFC 7591, 6749, 7009)
//! *    /mcp                                          the MCP server (Streamable HTTP)
//! ```
//!
//! Authorization goes only through OAuth. The user picks one workspace on the consent page, and
//! the grant (user, workspace, client) is what the tokens stand for, so the tools take no
//! workspace argument.

mod oauth;
mod tools;

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::routing::{any, get};
use chloe_controller::mcp::OAuthStore;

use crate::session::Shared;

pub use oauth::{Server, clear_resume_cookie, oauth_resume};

/// The authorization server and the MCP service.
pub struct Mcp {
    server: Arc<Server>,
    service: oauth_as::http::AuthorizationService<OAuthStore, oauth_as::server::SystemClock>,
    tasks: rmcp::task_manager::TaskManager,
    /// The grant that started each task; only it may read or cancel the task.
    task_owners: std::sync::Mutex<std::collections::HashMap<String, i64>>,
    /// The public origin (`https://chloe.example.com`), the OAuth issuer.
    issuer: String,
}

impl Mcp {
    /// Builds it from `[api] public_url`. Without one there is no MCP server.
    pub async fn new(
        shared_store: &chloe_controller::store::Store,
        public_url: &str,
    ) -> Result<Self> {
        let issuer = public_url.trim_end_matches('/').to_string();
        let store = shared_store
            .oauth_store()
            .await
            .context("load the OAuth clients and tokens")?;
        let server = Arc::new(oauth::authorization_server(&issuer, store));
        let service = oauth::service(server.clone())?;
        Ok(Self {
            server,
            service,
            tasks: rmcp::task_manager::TaskManager::new(),
            task_owners: Default::default(),
            issuer,
        })
    }

    fn resource(&self) -> String {
        format!("{}/mcp", self.issuer)
    }

    /// Revokes the tokens of a deleted grant.
    pub async fn revoke_grant(&self, id: i64) -> Result<()> {
        self.server
            .store()
            .revoke_subject(&chloe_controller::mcp::grant_subject(id))
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }
}

pub fn router(shared: Arc<Shared>) -> Router {
    if shared.mcp.is_none() {
        return Router::new();
    }
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(oauth::resource_metadata),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            any(oauth::protocol),
        )
        .route(
            "/oauth/authorize",
            get(oauth::authorize).post(oauth::consent),
        )
        .route("/oauth/{*rest}", any(oauth::protocol))
        .with_state(shared.clone())
        .merge(tools::router(shared))
}
