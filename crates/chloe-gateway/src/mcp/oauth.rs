//! The OAuth authorization server for the MCP server.
//!
//! oauth-as speaks the protocol (client registration, the token endpoint, refresh rotation,
//! revocation, metadata). chloe owns the authorization endpoint: the user signs in to the web UI,
//! picks one of their workspaces on the consent page, and the code is issued for a new grant
//! (user, workspace, client) whose id is the subject of every token it leads to.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::Json;
use axum::extract::{RawQuery, Request, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Redirect, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chloe_controller::mcp::{OAuthStore, grant_subject};
use chloe_controller::workspace::Workspace;
use oauth_as::http::{ApprovalDecision, AuthorizationService, ServiceBuilder};
use oauth_as::registration::{
    RegistrationAttempt, RegistrationConfig, RegistrationDecision, RegistrationPolicy,
};
use oauth_as::scope::ScopeSet;
use oauth_as::server::{AuthorizationServer, ServerConfig, SystemClock, UserApproval};
use oauth_as::{
    AuthorizationError, AuthorizationRequest, GrantType, Storage as _,
    ValidatedAuthorizationRequest,
};
use reqwest::Url;
use tracing::{info, warn};

use crate::ops;
use crate::session::Shared;
use crate::web::{self, WebConfig};

pub type Server = AuthorizationServer<OAuthStore>;

/// The one scope: operating the workspace's shell.
pub const SCOPE: &str = "shell";
const ACCESS_TOKEN_TTL: Duration = Duration::from_secs(60 * 60);
/// A refresh token chain ends after this; the user connects again.
const REFRESH_TOKEN_TTL: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// The authorization request waiting for the user to sign in, base64url of its query.
const RETURN_COOKIE: &str = "chloe_mcp_return";
const RETURN_COOKIE_PATH: &str = "/api/auth";
const RETURN_TTL_SECS: i64 = 10 * 60;

pub fn authorization_server(issuer: &str, store: OAuthStore) -> Server {
    let mut config = ServerConfig::new(issuer, format!("{issuer}/oauth/device"));
    config.authorization_endpoint = Some(format!("{issuer}/oauth/authorize"));
    config.token_endpoint = Some(format!("{issuer}/oauth/token"));
    config.device_authorization_endpoint = Some(format!("{issuer}/oauth/device_authorization"));
    config.introspection_endpoint = Some(format!("{issuer}/oauth/introspect"));
    config.revocation_endpoint = Some(format!("{issuer}/oauth/revoke"));
    let mut registration = RegistrationConfig::new();
    registration.registration_endpoint = Some(format!("{issuer}/oauth/register"));
    registration.allowed_grant_types = vec![GrantType::AuthorizationCode, GrantType::RefreshToken];
    registration.allowed_scopes = ScopeSet::parse(SCOPE).expect("a valid scope");
    config.registration = Some(Box::new(registration));
    config.scopes_supported = Some(vec![SCOPE.into()]);
    config.allowed_resources =
        Some(vec![format!("{issuer}/mcp").into_boxed_str()].into_boxed_slice());
    config.access_token_ttl = ACCESS_TOKEN_TTL;
    config.refresh_token_ttl = Some(REFRESH_TOKEN_TTL);
    AuthorizationServer::new(config, store).with_registration_policy(Box::new(Registration))
}

/// The protocol endpoints. The authorization endpoint is chloe's ([`authorize`]); the service's
/// own would need a subject before the user picks a workspace, so it refuses everything.
pub fn service(server: Arc<Server>) -> Result<AuthorizationService<OAuthStore, SystemClock>> {
    ServiceBuilder::new(server)
        .with_subject_resolver(|_| None)
        .with_approval_resolver(|_| ApprovalDecision::Deny)
        .build()
        .map_err(|e| anyhow::anyhow!("the OAuth service: {e:?}"))
}

/// Which clients may register: the authorization code grant to an https redirect URI, or to
/// loopback for desktop clients (RFC 8252). Anyone can register a client, so the consent page
/// shows its name and where it sends the user back.
struct Registration;

impl RegistrationPolicy for Registration {
    fn authorize(&self, attempt: &RegistrationAttempt<'_>) -> RegistrationDecision {
        let uris = &attempt.metadata.redirect_uris;
        if !uris.is_empty() && uris.iter().all(|uri| allowed_redirect(uri)) {
            RegistrationDecision::Allow
        } else {
            RegistrationDecision::Deny
        }
    }
}

fn allowed_redirect(uri: &str) -> bool {
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "https" => url.host().is_some(),
        "http" => matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
        _ => false,
    }
}

fn mcp(shared: &Shared) -> &super::Mcp {
    shared
        .mcp
        .as_deref()
        .expect("routes exist only with the MCP server")
}

/// oauth-as's endpoints: metadata, registration, token, revocation, introspection.
pub async fn protocol(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let request = if request.method() == axum::http::Method::POST
        && request.uri().path() == "/oauth/register"
    {
        match with_default_scope(request).await {
            Ok(request) => request,
            Err(status) => return status.into_response(),
        }
    } else {
        request
    };
    let response = mcp(&shared).service.handle(request).await;
    let (parts, body) = response.into_parts();
    Response::from_parts(parts, axum::body::Body::from(body.into_bytes()))
}

/// The largest registration request body read.
const REGISTRATION_BODY_LIMIT: usize = 64 * 1024;

/// oauth-as makes a registration's `scope` the most the client may ever request, and a
/// registration without one may request nothing. Clients such as ChatGPT register without a
/// `scope` and then ask for `shell` (from `scopes_supported`), so a registration that names no
/// scope gets [`SCOPE`], the only one there is.
async fn with_default_scope(request: Request) -> Result<Request, StatusCode> {
    let (mut parts, body) = request.into_parts();
    let bytes = axum::body::to_bytes(body, REGISTRATION_BODY_LIMIT)
        .await
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let bytes = match default_registration_scope(&bytes) {
        Some(rewritten) => {
            parts.headers.remove(header::CONTENT_LENGTH);
            rewritten.into()
        }
        None => bytes,
    };
    Ok(Request::from_parts(parts, axum::body::Body::from(bytes)))
}

/// The registration body with `scope` set to [`SCOPE`] if it names none; `None` to pass it on
/// unchanged (including a body that is not a JSON object, which oauth-as refuses itself).
fn default_registration_scope(body: &[u8]) -> Option<Vec<u8>> {
    let serde_json::Value::Object(mut metadata) = serde_json::from_slice(body).ok()? else {
        return None;
    };
    let named = match metadata.get("scope") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::String(s)) => !s.trim().is_empty(),
        Some(_) => true,
    };
    if named {
        return None;
    }
    metadata.insert("scope".into(), SCOPE.into());
    serde_json::to_vec(&metadata).ok()
}

/// RFC 9728: where clients get tokens for `/mcp`.
pub async fn resource_metadata(State(shared): State<Arc<Shared>>) -> Response {
    let mcp = mcp(&shared);
    Json(serde_json::json!({
        "resource": mcp.resource(),
        "authorization_servers": [mcp.issuer],
        "scopes_supported": [SCOPE],
        "bearer_methods_supported": ["header"],
        "resource_name": "chloe workspace shell",
    }))
    .into_response()
}

/// The URL of the resource metadata, for `WWW-Authenticate`.
pub fn resource_metadata_url(mcp: &super::Mcp) -> String {
    format!("{}/.well-known/oauth-protected-resource/mcp", mcp.issuer)
}

fn parse_request(query: &str) -> AuthorizationRequest<'static> {
    let url = Url::parse(&format!("http://localhost/?{query}")).expect("a query parses");
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    AuthorizationRequest::from_pairs(pairs)
}

/// A plain page for an authorization request that has no client to go back to. The consent
/// page itself is the web UI's (`/connect`).
fn error_page(message: &str) -> Response {
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Cannot connect - chloe</title>\
         </head><body><h1>Cannot connect</h1><p>{}</p></body></html>",
        escape(message)
    );
    let mut response = (StatusCode::BAD_REQUEST, html).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn authorization_error(error: AuthorizationError) -> Response {
    match error {
        AuthorizationError::Redirect(redirect) => {
            Redirect::to(&redirect.location()).into_response()
        }
        AuthorizationError::Direct(error) => error_page(&format!(
            "The authorization request is invalid: {}",
            describe(&error)
        )),
    }
}

fn describe(error: &oauth_as::ErrorResponse) -> String {
    error
        .error_description
        .as_deref()
        .map(str::to_string)
        .unwrap_or_else(|| format!("{:?}", error.error))
}

/// After sign-in, `/api/auth/continue` asks here where to go.
pub fn oauth_resume(headers: &HeaderMap) -> Option<String> {
    let value = web::cookie_value(headers, RETURN_COOKIE).filter(|v| !v.is_empty())?;
    let query = String::from_utf8(URL_SAFE_NO_PAD.decode(value).ok()?).ok()?;
    Some(format!("/oauth/authorize?{query}"))
}

/// Clears the cookie that [`oauth_resume`] reads.
pub fn clear_resume_cookie(shared: &Shared) -> Option<HeaderValue> {
    let web = WebConfig::of(shared)?;
    Some(web.cookie(RETURN_COOKIE, "", RETURN_COOKIE_PATH, 0))
}

async fn workspaces_for(shared: &Shared, login: &str) -> Result<Vec<Workspace>> {
    Ok(shared
        .controller
        .store()
        .list(&shared.owners_for(login).await?)
        .await?)
}

/// The authorization endpoint: validates the request, sends the user to sign in, then to the web
/// UI's consent page (`/connect`) with the same request.
pub async fn authorize(
    State(shared): State<Arc<Shared>>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let mcp = mcp(&shared);
    let query = query.unwrap_or_default();
    if let Err(error) = mcp
        .server
        .validate_authorization_request(&parse_request(&query))
        .await
    {
        return authorization_error(error);
    }
    let Some(web) = WebConfig::of(&shared) else {
        return error_page("the web UI is not configured");
    };
    let signed_in = match web::session_cookie(&headers) {
        Some(value) => match shared
            .controller
            .store()
            .authenticate_web_session(&value)
            .await
        {
            Ok(session) => session.is_some(),
            Err(e) => return error_page(&e.to_string()),
        },
        None => false,
    };
    if !signed_in {
        let mut response = Redirect::to("/login").into_response();
        let value = URL_SAFE_NO_PAD.encode(query.as_bytes());
        response.headers_mut().append(
            header::SET_COOKIE,
            web.cookie(RETURN_COOKIE, &value, RETURN_COOKIE_PATH, RETURN_TTL_SECS),
        );
        return response;
    }
    Redirect::to(&format!("/connect?{query}")).into_response()
}

async fn client_name(mcp: &super::Mcp, client_id: &str) -> Option<String> {
    let client = mcp
        .server
        .store()
        .get_client(&oauth_as::ClientId::new(client_id))
        .await
        .ok()
        .flatten();
    client.and_then(|c| c.name.clone())
}

/// What the consent page shows.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ConsentInfo {
    pub client_id: String,
    /// The name the client registered with. Anyone can register a client, so it proves nothing.
    pub client_name: Option<String>,
    /// Where the browser goes back after the answer.
    pub redirect_host: String,
    /// The workspaces the user may choose.
    pub workspaces: Vec<ConsentWorkspace>,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ConsentWorkspace {
    pub id: i64,
    /// The name as in `ssh <login>+<name>@...`.
    pub name: String,
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConsentDecision {
    /// The authorization request: the query of `/connect`.
    pub request: String,
    pub allow: bool,
    /// The chosen workspace; required with `allow`.
    #[serde(default)]
    pub workspace_id: Option<i64>,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ConsentResult {
    /// Where to send the browser: the client's redirect URI with the code, or with
    /// `access_denied`.
    pub redirect: String,
}

fn enabled(shared: &Shared) -> Result<&super::Mcp, ops::Error> {
    shared
        .mcp
        .as_deref()
        .ok_or_else(|| ops::Error::NotFound("the MCP server is not enabled".into()))
}

async fn validate(
    mcp: &super::Mcp,
    request: &str,
) -> Result<ValidatedAuthorizationRequest, ops::Error> {
    let request = request.strip_prefix('?').unwrap_or(request);
    mcp.server
        .validate_authorization_request(&parse_request(request))
        .await
        .map_err(|error| match error {
            AuthorizationError::Direct(error) => ops::Error::Invalid(format!(
                "the authorization request is invalid: {}",
                describe(&error)
            )),
            AuthorizationError::Redirect(redirect) => ops::Error::Invalid(format!(
                "the authorization request is invalid: {}",
                describe(&redirect.error)
            )),
        })
}

/// The consent page's data for an authorization request.
pub async fn consent_info(
    shared: &Shared,
    login: &str,
    request: &str,
) -> Result<ConsentInfo, ops::Error> {
    let mcp = enabled(shared)?;
    let validated = validate(mcp, request).await?;
    let workspaces = workspaces_for(shared, login)
        .await
        .map_err(|e| ops::Error::Internal(format!("{e:#}")))?;
    Ok(ConsentInfo {
        client_id: validated.client_id.as_str().to_string(),
        client_name: client_name(mcp, validated.client_id.as_str()).await,
        redirect_host: Url::parse(&validated.redirect_uri)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default(),
        workspaces: workspaces
            .iter()
            .map(|ws| ConsentWorkspace {
                id: ws.id,
                name: ws.display_name(),
            })
            .collect(),
    })
}

/// The user's answer: on allow, creates the grant and issues the code for it.
pub async fn decide(
    shared: &Shared,
    login: &str,
    decision: ConsentDecision,
) -> Result<ConsentResult, ops::Error> {
    let mcp = enabled(shared)?;
    let validated = validate(mcp, &decision.request).await?;
    if !decision.allow {
        info!(target: "audit", via = "mcp", login, client = validated.client_id.as_str(), "MCP authorization denied");
        return Ok(ConsentResult {
            redirect: validated.denied().location(),
        });
    }
    // The workspace must be one the user can open now, not merely one named in the request.
    let workspaces = workspaces_for(shared, login)
        .await
        .map_err(|e| ops::Error::Internal(format!("{e:#}")))?;
    let workspace = decision
        .workspace_id
        .and_then(|id| workspaces.into_iter().find(|ws| ws.id == id))
        .ok_or_else(|| ops::Error::Invalid("choose one of your workspaces".into()))?;
    let client_name = client_name(mcp, validated.client_id.as_str()).await;
    let store = shared.controller.store();
    let grant = store
        .create_mcp_grant(
            login,
            workspace.id,
            validated.client_id.as_str(),
            client_name.as_deref(),
        )
        .await?;
    let approval = UserApproval::granted(&validated, grant_subject(grant.id));
    match mcp.server.issue_authorization_code(approval).await {
        Ok(response) => {
            info!(
                target: "audit",
                via = "mcp",
                login,
                grant = grant.id,
                client = validated.client_id.as_str(),
                client_name,
                workspace = workspace.display_name(),
                "MCP authorization granted"
            );
            Ok(ConsentResult {
                redirect: response.location(&validated.redirect_uri),
            })
        }
        Err(error) => {
            warn!("failed to issue an authorization code: {error:?}");
            let _ = store.delete_mcp_grant(login, grant.id).await;
            Err(ops::Error::Internal(
                "could not issue an authorization code".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_https_and_loopback_redirects_only() {
        assert!(allowed_redirect("https://claude.ai/api/mcp/auth_callback"));
        assert!(allowed_redirect("http://localhost:33418/callback"));
        assert!(allowed_redirect("http://127.0.0.1/cb"));
        assert!(!allowed_redirect("http://example.com/cb"));
        assert!(!allowed_redirect("https://user@example.com/cb"));
        assert!(!allowed_redirect("https://example.com/cb#x"));
        assert!(!allowed_redirect("javascript:alert(1)"));
        assert!(!allowed_redirect("myapp://cb"));
    }

    #[test]
    fn registration_without_scope_gets_shell() {
        let scope_of = |body: &str| -> Option<serde_json::Value> {
            let rewritten = default_registration_scope(body.as_bytes())?;
            let value: serde_json::Value = serde_json::from_slice(&rewritten).unwrap();
            Some(value["scope"].clone())
        };
        assert_eq!(
            scope_of(r#"{"redirect_uris":["https://chatgpt.com/cb"]}"#),
            Some("shell".into())
        );
        assert_eq!(scope_of(r#"{"scope":""}"#), Some("shell".into()));
        assert_eq!(scope_of(r#"{"scope":null}"#), Some("shell".into()));
        assert_eq!(scope_of(r#"{"scope":"shell"}"#), None);
        assert_eq!(scope_of(r#"{"scope":"admin"}"#), None);
        assert_eq!(scope_of("not json"), None);
        assert_eq!(scope_of("[]"), None);
    }

    #[test]
    fn escapes_html() {
        assert_eq!(
            escape("<a href=\"x\">'&"),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;"
        );
    }
}
